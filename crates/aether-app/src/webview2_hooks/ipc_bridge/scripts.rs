use super::super::AsWebViewRef;
use super::bridge::post_chrome_json;
use crate::app_runtime::LocaleStrings;
use crate::translator::{TranslateError, TranslateResult};

/// Builds an outbound Rust->page JSON payload tagged strictly with the per-tab outbound nonce
/// (`__aetherOutToken`), NEVER embedding the inbound auth token (`__aetherToken`).
pub(super) fn build_outbound_tab_bridge_payload(
    outbound_nonce: &str,
    mut payload: serde_json::Value,
) -> String {
    if let Some(obj) = payload.as_object_mut() {
        obj.remove("__aetherToken");
        obj.insert(
            "__aetherOutToken".to_string(),
            serde_json::Value::String(outbound_nonce.to_string()),
        );
    }
    payload.to_string()
}

fn post_tab_bridge_json<W: AsWebViewRef + ?Sized>(
    webview: &W,
    tab_id: &str,
    payload: serde_json::Value,
) -> bool {
    let Some(outbound_nonce) = super::bridge::get_tab_outbound_token(tab_id) else {
        return false;
    };
    let encoded = build_outbound_tab_bridge_payload(&outbound_nonce, payload);
    post_chrome_json(webview, &encoded)
}

#[allow(clippy::too_many_arguments)]
pub fn send_selection_translation_start<W: AsWebViewRef + ?Sized>(
    webview: &W,
    tab_id: &str,
    request_id: &str,
    source_text: &str,
    source_lang: &str,
    target_lang: &str,
    truncated: bool,
    origin: &str,
) {
    let payload = serde_json::json!({
        "__aetherBridge": "selection-translation-start",
        "requestId": request_id,
        "sourceText": source_text,
        "sourceLang": source_lang,
        "targetLang": target_lang,
        "truncated": truncated,
        "origin": origin,
    });
    let _ = post_tab_bridge_json(webview, tab_id, payload);
}

pub fn send_selection_translation_result<W: AsWebViewRef + ?Sized>(
    webview: &W,
    tab_id: &str,
    request_id: &str,
    result: &Result<TranslateResult, TranslateError>,
    target_lang: &str,
    truncated: bool,
) {
    let payload = match result {
        Ok(res) => serde_json::json!({
            "__aetherBridge": "selection-translation-result",
            "requestId": request_id,
            "ok": true,
            "translatedText": res.translated_text,
            "detectedSourceLang": res.detected_source_lang,
            "targetLang": res.target_lang,
            "provider": res.provider,
            "cached": res.cached,
            "truncated": truncated || res.truncated,
            "errorCode": serde_json::Value::Null,
            "errorMessage": serde_json::Value::Null,
        }),
        Err(err) => serde_json::json!({
            "__aetherBridge": "selection-translation-result",
            "requestId": request_id,
            "ok": false,
            "translatedText": serde_json::Value::Null,
            "detectedSourceLang": serde_json::Value::Null,
            "targetLang": target_lang,
            "provider": serde_json::Value::Null,
            "cached": false,
            "truncated": truncated,
            "errorCode": err.code.as_str(),
            "errorMessage": err.message,
        }),
    };
    let _ = post_tab_bridge_json(webview, tab_id, payload);
}

pub fn update_selection_toolbar_locale<W: AsWebViewRef + ?Sized>(
    webview: &W,
    tab_id: &str,
    locale: &LocaleStrings,
) {
    let payload = serde_json::json!({
        "__aetherBridge": "selection-labels",
        "dir": locale.dir,
        "locale": locale.lang,
        "labels": locale.selection_labels_json(),
    });
    let _ = post_tab_bridge_json(webview, tab_id, payload);
}

pub(crate) fn map_selection_theme_scheme(theme: &str) -> &'static str {
    match theme.trim().to_ascii_lowercase().as_str() {
        "light" | "paper" => "light",
        "dark" | "midnight" | "nord" | "rose-pine" | "forest" => "dark",
        _ => "auto",
    }
}

pub fn update_selection_toolbar_theme<W: AsWebViewRef + ?Sized>(
    webview: &W,
    tab_id: &str,
    theme: &str,
) {
    let payload = serde_json::json!({
        "__aetherBridge": "selection-theme",
        "scheme": map_selection_theme_scheme(theme),
    });
    let _ = post_tab_bridge_json(webview, tab_id, payload);
}

fn canonical_expected_origin(raw: &str) -> Result<String, String> {
    let parsed = url::Url::parse(raw.trim())
        .map_err(|_| "Invalid expected autofill origin".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none_or(str::is_empty)
    {
        return Err("Expected autofill origin must be an http:// or https:// URL".to_string());
    }
    let origin = parsed.origin().ascii_serialization();
    if origin.is_empty() || origin == "null" {
        return Err("Expected autofill origin cannot be opaque".to_string());
    }
    Ok(origin)
}

/// Injects saved credentials into the active page's visible login form (top frame only),
/// asserting `window.location.origin === expected_origin` and zeroizing all secret JS
/// buffers immediately after evaluation.
pub fn fill_credentials_in_tab_for_origin<W: AsWebViewRef + ?Sized>(
    webview: &W,
    username: &str,
    password: &str,
    expected_origin: &str,
) -> Result<(), String> {
    let script = build_credentials_fill_script(username, password, Some(expected_origin), false)?;
    webview.wv_eval(&script)
}

/// Injects a freshly generated password into the active/new-password input(s) (top frame only),
/// asserting `window.location.origin === expected_origin` and zeroizing all secret JS
/// buffers immediately after evaluation.
pub fn fill_generated_password_in_tab_for_origin<W: AsWebViewRef + ?Sized>(
    webview: &W,
    password: &str,
    expected_origin: &str,
) -> Result<(), String> {
    let script = build_generated_password_fill_script(password, Some(expected_origin))?;
    webview.wv_eval(&script)
}

pub(super) fn build_credentials_fill_script(
    username: &str,
    password: &str,
    expected_origin: Option<&str>,
    only_if_empty: bool,
) -> Result<aether_vault::Zeroizing<String>, String> {
    let origin_guard = match expected_origin {
        Some(raw) => {
            let origin = canonical_expected_origin(raw)?;
            let origin_json = serde_json::to_string(&origin)
                .map_err(|e| format!("Failed serializing expected origin: {e}"))?;
            format!("  if (window.location.origin !== {origin_json}) return false;\n")
        }
        None => String::new(),
    };
    let user_json = aether_vault::Zeroizing::new(
        serde_json::to_string(username).unwrap_or_else(|_| "\"\"".into()),
    );
    let pass_json = aether_vault::Zeroizing::new(
        serde_json::to_string(password).unwrap_or_else(|_| "\"\"".into()),
    );
    let only_if_empty_js = if only_if_empty { "true" } else { "false" };
    let script = aether_vault::Zeroizing::new(format!(
        r#"(() => {{
  if (window !== window.top) return false;
{origin_guard}  const USERNAME = {user_json_str};
  const PASSWORD = {pass_json_str};
  const ONLY_IF_EMPTY = {only_if_empty_js};
  const isVisible = (el) => {{
    if (!el || el.disabled || el.readOnly) return false;
    const style = window.getComputedStyle(el);
    if (!style || style.display === 'none' || style.visibility === 'hidden') return false;
    const r = el.getBoundingClientRect();
    return r.width > 4 && r.height > 4;
  }};
  const collectInputs = (root) => {{
    const res = [];
    const walk = (node) => {{
      if (!node || !node.querySelectorAll) return;
      const direct = node.querySelectorAll('input');
      for (let i = 0; i < direct.length; i++) res.push(direct[i]);
      const all = node.querySelectorAll('*');
      for (let i = 0; i < all.length; i++) {{
        if (all[i].shadowRoot) walk(all[i].shadowRoot);
      }}
    }};
    walk(root || document);
    return res;
  }};
  const autofillMarks = new WeakMap();
  const setNativeValue = (el, val) => {{
    if (!el || val == null) return false;
    const strVal = String(val);
    if (ONLY_IF_EMPTY && el.value && el.value.length > 0) return false;
    const prevVal = el.value;
    const desc = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value');
    if (desc && typeof desc.set === 'function') {{
      desc.set.call(el, strVal);
    }} else {{
      el.value = strVal;
    }}
    try {{
      if (el._valueTracker && typeof el._valueTracker.setValue === 'function') {{
        el._valueTracker.setValue(prevVal === strVal ? '' : prevVal);
      }}
    }} catch (_) {{}}
    try {{ autofillMarks.set(el, Date.now()); }} catch (_) {{}}
    try {{
      el.dispatchEvent(new InputEvent('input', {{ bubbles: true, cancelable: true, data: strVal, inputType: 'insertText' }}));
    }} catch (_) {{
      el.dispatchEvent(new Event('input', {{ bubbles: true }}));
    }}
    el.dispatchEvent(new Event('change', {{ bubbles: true }}));
    return true;
  }};

  const allInputs = collectInputs(document).filter(isVisible);
  const passInputs = allInputs.filter((el) => (el.type || '').toLowerCase() === 'password');
  const activeEl = document.activeElement;
  let targetPass = (activeEl && activeEl.tagName === 'INPUT' && (activeEl.type || '').toLowerCase() === 'password')
    ? activeEl
    : passInputs.find((el) => {{
        const ac = (el.getAttribute('autocomplete') || '').toLowerCase();
        return ac !== 'new-password';
      }}) || passInputs[0] || null;
  if (ONLY_IF_EMPTY && targetPass && targetPass.value && targetPass.value.length > 0) {{
    return false;
  }}

  const isUsernameLike = (el) => {{
    const t = (el.type || 'text').toLowerCase();
    if (t !== 'text' && t !== 'email' && t !== 'tel' && t !== 'url') return false;
    if (t === 'email') return true;
    const ac = (el.getAttribute('autocomplete') || '').toLowerCase();
    if (ac.includes('username') || ac.includes('email')) return true;
    const hint = `${{el.name || ''}} ${{el.id || ''}} ${{el.placeholder || ''}} ${{el.getAttribute('aria-label') || ''}}`.toLowerCase();
    return /(user|email|e-mail|mail|login|account|nick|handle|kullanici|eposta|hesap|telefon|phone|mobile|numara)/i.test(hint);
  }};

  let targetUser = null;
  if (targetPass && targetPass.form) {{
    const formInputs = collectInputs(targetPass.form).filter(isVisible);
    targetUser = formInputs.find(isUsernameLike) || null;
    if (!targetUser) {{
      const pIdx = formInputs.indexOf(targetPass);
      for (let i = pIdx - 1; i >= 0; i--) {{
        const t = (formInputs[i].type || 'text').toLowerCase();
        if (t === 'text' || t === 'email' || t === 'tel') {{ targetUser = formInputs[i]; break; }}
      }}
    }}
  }}
  if (!targetUser && targetPass) {{
    const pIdx = allInputs.indexOf(targetPass);
    for (let i = pIdx - 1; i >= 0; i--) {{
      const t = (allInputs[i].type || 'text').toLowerCase();
      if (t === 'text' || t === 'email' || t === 'tel') {{ targetUser = allInputs[i]; break; }}
    }}
  }}
  if (!targetUser) {{
    if (activeEl && activeEl.tagName === 'INPUT' && isUsernameLike(activeEl)) {{
      targetUser = activeEl;
    }} else {{
      targetUser = allInputs.find(isUsernameLike) || null;
    }}
  }}

  let changed = false;
  if (targetUser && USERNAME) changed = setNativeValue(targetUser, USERNAME) || changed;
  if (targetPass && PASSWORD) changed = setNativeValue(targetPass, PASSWORD) || changed;
  return changed;
}})()"#,
        user_json_str = *user_json,
        pass_json_str = *pass_json,
    ));
    Ok(script)
}

pub(super) fn build_generated_password_fill_script(
    password: &str,
    expected_origin: Option<&str>,
) -> Result<aether_vault::Zeroizing<String>, String> {
    let origin_guard = match expected_origin {
        Some(raw) => {
            let origin = canonical_expected_origin(raw)?;
            let origin_json = serde_json::to_string(&origin)
                .map_err(|e| format!("Failed serializing expected origin: {e}"))?;
            format!("  if (window.location.origin !== {origin_json}) return false;\n")
        }
        None => String::new(),
    };
    let pass_json = aether_vault::Zeroizing::new(
        serde_json::to_string(password).unwrap_or_else(|_| "\"\"".into()),
    );
    let script = aether_vault::Zeroizing::new(format!(
        r#"(() => {{
  if (window !== window.top) return false;
{origin_guard}  const PASSWORD = {pass_json_str};
  if (!PASSWORD) return false;
  const isVisible = (el) => {{
    if (!el || el.disabled || el.readOnly) return false;
    const style = window.getComputedStyle(el);
    if (!style || style.display === 'none' || style.visibility === 'hidden') return false;
    const r = el.getBoundingClientRect();
    return r.width > 4 && r.height > 4;
  }};
  const collectInputs = (root) => {{
    const res = [];
    const walk = (node) => {{
      if (!node || !node.querySelectorAll) return;
      const direct = node.querySelectorAll('input');
      for (let i = 0; i < direct.length; i++) res.push(direct[i]);
      const all = node.querySelectorAll('*');
      for (let i = 0; i < all.length; i++) {{
        if (all[i].shadowRoot) walk(all[i].shadowRoot);
      }}
    }};
    walk(root || document);
    return res;
  }};
  const autofillMarks = new WeakMap();
  const setNativeValue = (el, val) => {{
    if (!el || val == null) return false;
    const strVal = String(val);
    const prevVal = el.value;
    const desc = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value');
    if (desc && typeof desc.set === 'function') {{
      desc.set.call(el, strVal);
    }} else {{
      el.value = strVal;
    }}
    try {{
      if (el._valueTracker && typeof el._valueTracker.setValue === 'function') {{
        el._valueTracker.setValue(prevVal === strVal ? '' : prevVal);
      }}
    }} catch (_) {{}}
    try {{ autofillMarks.set(el, Date.now()); }} catch (_) {{}}
    try {{
      el.dispatchEvent(new InputEvent('input', {{ bubbles: true, cancelable: true, data: strVal, inputType: 'insertText' }}));
    }} catch (_) {{
      el.dispatchEvent(new Event('input', {{ bubbles: true }}));
    }}
    el.dispatchEvent(new Event('change', {{ bubbles: true }}));
    return true;
  }};
  const isConfirmLike = (el) => {{
    const ac = (el.getAttribute('autocomplete') || '').toLowerCase();
    if (ac === 'new-password') return true;
    const hint = `${{el.name || ''}} ${{el.id || ''}} ${{el.placeholder || ''}} ${{el.getAttribute('aria-label') || ''}}`.toLowerCase();
    return /(confirm|repeat|verify|retype|again|password2|pw2|pass2|tekrar|dogrula)/i.test(hint);
  }};
  const isCurrentPass = (el) => {{
    const ac = (el.getAttribute('autocomplete') || '').toLowerCase();
    return ac === 'current-password';
  }};

  const allPass = collectInputs(document).filter((el) => (el.type || '').toLowerCase() === 'password' && isVisible(el));
  if (allPass.length === 0) return false;
  const activeEl = document.activeElement;
  const activeIsPass = activeEl && activeEl.tagName === 'INPUT' && (activeEl.type || '').toLowerCase() === 'password' && isVisible(activeEl);
  const targets = new Set();

  if (activeIsPass) {{
    targets.add(activeEl);
    const scope = activeEl.form ? collectInputs(activeEl.form).filter((el) => (el.type || '').toLowerCase() === 'password' && isVisible(el)) : allPass;
    for (const el of scope) {{
      if (el === activeEl || isCurrentPass(el)) continue;
      if (isConfirmLike(el)) targets.add(el);
    }}
    if (targets.size === 1 && scope.length === 2 && !scope.some(isCurrentPass)) {{
      for (const el of scope) targets.add(el);
    }}
  }} else {{
    const newPass = allPass.filter((el) => (el.getAttribute('autocomplete') || '').toLowerCase() === 'new-password');
    if (newPass.length > 0) {{
      for (const el of newPass) targets.add(el);
    }} else {{
      const nonCurrent = allPass.filter((el) => !isCurrentPass(el));
      const pool = nonCurrent.length > 0 ? nonCurrent : allPass;
      if (pool.length <= 2) {{
        for (const el of pool) targets.add(el);
      }} else {{
        targets.add(pool[0]);
      }}
    }}
  }}

  let changed = false;
  for (const el of targets) {{
    changed = setNativeValue(el, PASSWORD) || changed;
  }}
  return changed;
}})()"#,
        pass_json_str = *pass_json,
    ));
    Ok(script)
}

/// Defense-in-depth document-start WebRTC guard for proxied/Tor lanes: wraps
/// `RTCPeerConnection` and `webkitRTCPeerConnection` to force `iceTransportPolicy: 'relay'`
/// and strip non-proxied STUN servers so UDP ICE probes never leak the host IP.
/// Uses `Object.create(Orig.prototype)` with a non-writable/non-configurable `constructor`
/// and a null-prototype `safe` config populated via `Object.defineProperty` so page code
/// cannot reach `Orig` via `Wrapped.prototype.constructor` or intercept keys via `Object.prototype`.
pub(in crate::webview2_hooks) fn build_webrtc_guard_js() -> &'static str {
    r#"(() => {
  try {
    const defineProperty = Object.defineProperty;
    const objectCreate = Object.create;
    const objectKeys = Object.keys;
    const patch = (name) => {
      const Orig = window[name];
      if (typeof Orig !== 'function') return;
      const Wrapped = function (config, constraints) {
        const safe = objectCreate(null);
        if (config && typeof config === 'object') {
          const keys = objectKeys(config);
          for (let i = 0; i < keys.length; i++) {
            const k = keys[i];
            if (k === 'iceTransportPolicy' || k === 'iceServers') continue;
            defineProperty(safe, k, {
              value: config[k],
              enumerable: true,
              writable: true,
              configurable: true,
            });
          }
        }
        defineProperty(safe, 'iceTransportPolicy', {
          value: 'relay',
          enumerable: true,
          writable: false,
          configurable: false,
        });
        defineProperty(safe, 'iceServers', {
          value: [],
          enumerable: true,
          writable: false,
          configurable: false,
        });
        return arguments.length > 1 ? new Orig(safe, constraints) : new Orig(safe);
      };
      const wrappedProto = objectCreate(Orig.prototype);
      defineProperty(wrappedProto, 'constructor', {
        value: Wrapped,
        writable: false,
        configurable: false,
        enumerable: false,
      });
      defineProperty(Wrapped, 'prototype', {
        value: wrappedProto,
        writable: false,
        configurable: false,
        enumerable: false,
      });
      defineProperty(window, name, {
        value: Wrapped,
        configurable: false,
        writable: false,
        enumerable: true,
      });
    };
    patch('RTCPeerConnection');
    patch('webkitRTCPeerConnection');
  } catch (_) {}
})();"#
}

const PASSWORD_MANAGER_JS_TEMPLATE: &str = include_str!("../scripts/password_manager.js");

/// Builds the top-frame Password Manager & Autofill detector script using the same
/// closure-scoped per-tab CSPRNG `TOKEN_JSON` (never exposed on `window`), including
/// a closed Shadow-DOM inline autofill trigger pill for focused password, card, and address inputs.
pub(super) fn build_password_manager_js(token: &str) -> String {
    let token_literal =
        serde_json::to_string(&format!("\"{token}\"")).unwrap_or_else(|_| "\"\\\"\\\"\"".into());
    PASSWORD_MANAGER_JS_TEMPLATE
        .replace("\r\n", "\n")
        .trim_end()
        .replace("\"__AETHER_TOKEN_JSON__\"", &token_literal)
}

const SELECTION_TOOLBAR_JS_TEMPLATE: &str = include_str!("../scripts/selection_toolbar.js");

/// Builds the Floating Selection Mini-Toolbar & Pinned Translation Card script with separate
/// closure-scoped per-tab CSPRNG tokens: `TOKEN_JSON` for JS->Rust authentication (NEVER sent
/// outbound via `PostWebMessageAsJson` or exposed on `window`) and `OUT_TOKEN_JSON` for
/// Rust->JS UI dispatch messages.
pub(super) fn build_selection_mini_toolbar_js(
    auth_token: &str,
    outbound_nonce: &str,
    locale: &LocaleStrings,
) -> String {
    let token_literal = serde_json::to_string(&format!("\"{auth_token}\""))
        .unwrap_or_else(|_| "\"\\\"\\\"\"".into());
    let out_token_literal = serde_json::to_string(&format!("\"{outbound_nonce}\""))
        .unwrap_or_else(|_| "\"\\\"\\\"\"".into());
    let labels_json = locale.selection_labels_json().to_string();
    let dir_literal = serde_json::to_string(locale.dir).unwrap_or_else(|_| "\"ltr\"".into());
    let locale_literal = serde_json::to_string(&locale.lang).unwrap_or_else(|_| "\"en\"".into());
    SELECTION_TOOLBAR_JS_TEMPLATE
        .replace("\r\n", "\n")
        .trim_end()
        .replace("\"__AETHER_TOKEN_JSON__\"", &token_literal)
        .replace("\"__AETHER_OUT_TOKEN_JSON__\"", &out_token_literal)
        .replace("__AETHER_SELECTION_LABELS_JSON__", &labels_json)
        .replace("\"__AETHER_UI_DIR__\"", &dir_literal)
        .replace("\"__AETHER_UI_LOCALE__\"", &locale_literal)
}

/// Builds a lightweight top-frame monitor for Picture-in-Picture state (`isPip`)
/// and passive debounced / `pagehide` `scrollY` reporting, authenticated with `TOKEN_JSON`.
pub(super) fn build_media_and_scroll_monitor_js(token: &str) -> String {
    let token_literal =
        serde_json::to_string(&format!("\"{token}\"")).unwrap_or_else(|_| "\"\\\"\\\"\"".into());
    format!(
        r#"(() => {{
  if (window !== window.top) return;
  const TOKEN_JSON = {token_literal};
  const postMsg = window.chrome && window.chrome.webview && window.chrome.webview.postMessage
    ? window.chrome.webview.postMessage.bind(window.chrome.webview)
    : null;
  if (!postMsg || !TOKEN_JSON) return;

  const hasPipActive = () => {{
    let el = document.pictureInPictureElement;
    while (el && el.shadowRoot && el.shadowRoot.pictureInPictureElement) {{
      el = el.shadowRoot.pictureInPictureElement;
    }}
    return Boolean(el);
  }};
  let lastPip = hasPipActive();
  const reportPip = (forceState) => {{
    const isPip = typeof forceState === 'boolean' ? forceState : hasPipActive();
    if (isPip !== lastPip) {{
      lastPip = isPip;
      postMsg('{{"__aetherToken":' + TOKEN_JSON + ',"__aetherMediaState":{{"isPip":' + (isPip ? 'true' : 'false') + '}}}}');
    }}
  }};
  document.addEventListener('enterpictureinpicture', () => reportPip(true), true);
  document.addEventListener('leavepictureinpicture', () => reportPip(), true);

  const canTrackScroll = () => {{
    const p = (location && location.protocol) || '';
    return p === 'http:' || p === 'https:' || p === 'file:';
  }};
  let lastScrollY = -1;
  let scrollTimer = null;
  const reportScroll = () => {{
    if (!canTrackScroll()) return;
    const y = Math.max(0, Math.round(window.scrollY || window.pageYOffset || 0));
    if (y !== lastScrollY) {{
      lastScrollY = y;
      postMsg('{{"__aetherToken":' + TOKEN_JSON + ',"__aetherScrollY":' + y + '}}');
    }}
  }};
  window.addEventListener('scroll', () => {{
    if (!canTrackScroll()) return;
    if (scrollTimer) clearTimeout(scrollTimer);
    scrollTimer = setTimeout(reportScroll, 350);
  }}, {{ passive: true }});
  document.addEventListener('visibilitychange', () => {{
    reportPip();
    if (document.hidden) reportScroll();
  }}, true);
  window.addEventListener('pagehide', () => {{
    reportPip(false);
    reportScroll();
  }}, true);
}})()"#
    )
}

/// Combines the Selection Mini-Toolbar, Password Manager, and Media/Scroll Monitor scripts into
/// a single top-frame script wrapped in isolated `try { ... } catch {}` IIFEs so all three
/// register via one `AddScriptToExecuteOnDocumentCreated` COM call.
pub(super) fn build_combined_page_bridge_js(
    auth_token: &str,
    outbound_nonce: &str,
    locale: &LocaleStrings,
) -> String {
    let sel_js = build_selection_mini_toolbar_js(auth_token, outbound_nonce, locale);
    let pass_js = build_password_manager_js(auth_token);
    let ms_js = build_media_and_scroll_monitor_js(auth_token);
    format!(
        "(() => {{\n  if (window !== window.top) return;\n  try {{ {}; }} catch (_) {{}}\n  try {{ {}; }} catch (_) {{}}\n  try {{ {}; }} catch (_) {{}}\n}})()",
        sel_js.trim_end_matches(';'),
        pass_js.trim_end_matches(';'),
        ms_js.trim_end_matches(';'),
    )
}
