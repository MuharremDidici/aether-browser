use super::super::AsWebViewRef;
use super::bridge::post_chrome_json;
use crate::app_runtime::LocaleStrings;

pub fn show_selection_translation<W: AsWebViewRef + ?Sized>(webview: &W, translated: &str) {
    let payload = serde_json::json!({
        "__aetherBridge": "selection-translation",
        "text": translated,
    })
    .to_string();
    let _ = post_chrome_json(webview, &payload);
}

#[allow(dead_code)]
pub fn update_selection_toolbar_locale<W: AsWebViewRef + ?Sized>(
    webview: &W,
    locale: &LocaleStrings,
) {
    let payload = serde_json::json!({
        "__aetherBridge": "selection-labels",
        "labels": {
            "copy": locale.mini_copy,
            "search": locale.mini_search,
            "open": locale.mini_open,
            "translate": locale.mini_translate,
        },
    })
    .to_string();
    let _ = post_chrome_json(webview, &payload);
}

/// Injects saved credentials into the active page's visible login form (top frame only),
/// using `HTMLInputElement.prototype` native value setter and resetting React `_valueTracker`
/// so React/Vue/SPA controlled inputs pick up the values without triggering user-input tracking.
pub fn fill_credentials_in_tab<W: AsWebViewRef + ?Sized>(
    webview: &W,
    username: &str,
    password: &str,
) {
    fill_credentials_in_tab_impl(webview, username, password, false);
}

/// Safe auto-fill variant used on field focus: only populates empty username/password inputs.
#[allow(dead_code)]
pub fn fill_credentials_in_tab_if_empty<W: AsWebViewRef + ?Sized>(
    webview: &W,
    username: &str,
    password: &str,
) {
    fill_credentials_in_tab_impl(webview, username, password, true);
}

fn fill_credentials_in_tab_impl<W: AsWebViewRef + ?Sized>(
    webview: &W,
    username: &str,
    password: &str,
    only_if_empty: bool,
) {
    let user_json = serde_json::to_string(username).unwrap_or_else(|_| "\"\"".into());
    let pass_json = serde_json::to_string(password).unwrap_or_else(|_| "\"\"".into());
    let only_if_empty_js = if only_if_empty { "true" } else { "false" };
    let script = format!(
        r#"(() => {{
  if (window !== window.top) return false;
  const USERNAME = {user_json};
  const PASSWORD = {pass_json};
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
    try {{ el.__aetherAutofilledAt = Date.now(); }} catch (_) {{}}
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
}})()"#
    );
    let _ = webview.wv_eval(&script);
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

/// Builds the Floating Selection Mini-Toolbar script with a closure-scoped per-tab CSPRNG
/// authentication token (NEVER exposed on `window`, preventing untrusted page JS from spoofing
/// `window.chrome.webview.postMessage`!).
pub(super) fn build_selection_mini_toolbar_js(token: &str, locale: &LocaleStrings) -> String {
    let token_literal =
        serde_json::to_string(&format!("\"{token}\"")).unwrap_or_else(|_| "\"\\\"\\\"\"".into());
    let labels_json = serde_json::json!({
        "copy": locale.mini_copy,
        "search": locale.mini_search,
        "open": locale.mini_open,
        "translate": locale.mini_translate,
    })
    .to_string();
    format!(
        r#"(() => {{
  if (window !== window.top) return;
  let selectionLabels = {labels_json};
  const TOKEN_JSON = {token_literal};
  const wvBridge = window.chrome && window.chrome.webview ? window.chrome.webview : null;
  const postMsg = wvBridge && wvBridge.postMessage
    ? wvBridge.postMessage.bind(wvBridge)
    : null;
  const jsonStringify = JSON.stringify;
  const strFn = String;
  const strSlice = String.prototype.slice;
  let host = null, shadow = null, transBox = null, lastText = '';

  const sendAuthenticated = (action, text) => {{
    if (!postMsg || !TOKEN_JSON || !text) return;
    if (action !== 'copy' && action !== 'search' && action !== 'open' && action !== 'translate') return;
    const safeText = strSlice.call(strFn(text), 0, 8192);
    const encodedText = jsonStringify(safeText);
    if (typeof encodedText !== 'string') return;
    postMsg('{{"__aetherToken":' + TOKEN_JSON + ',"__aetherSelection":"' + action + '","text":' + encodedText + '}}');
  }};

  const removePill = () => {{
    if (host && host.parentNode) host.parentNode.removeChild(host);
    host = null; shadow = null; transBox = null;
  }};

  const showSelectionTranslation = (translated) => {{
    if (!transBox) {{
      showPill();
    }}
    if (transBox) {{
      transBox.style.display = 'block';
      transBox.textContent = translated || '';
      return;
    }}
    removePill();
    host = document.createElement('div');
    host.style.cssText = 'position:fixed;z-index:2147483647;top:16px;right:16px;pointer-events:none;';
    shadow = host.attachShadow({{ mode: 'closed' }});
    const wrap = document.createElement('div');
    wrap.style.cssText = 'pointer-events:auto;font-family:-apple-system,Segoe UI,Inter,sans-serif;font-size:12px;background:#12151f;color:#c7d2fe;border:1px solid rgba(255,255,255,0.14);border-radius:10px;box-shadow:0 8px 24px rgba(0,0,0,0.45);padding:8px 10px;max-width:340px;line-height:1.4;user-select:text;';
    wrap.textContent = translated || '';
    shadow.appendChild(wrap);
    document.documentElement.appendChild(host);
  }};

  if (wvBridge && wvBridge.addEventListener) {{
    wvBridge.addEventListener('message', (ev) => {{
      if (!ev || ev.isTrusted === false) return;
      const d = ev.data;
      if (!d || typeof d !== 'object') return;
      if (d.__aetherBridge === 'selection-translation') {{
        showSelectionTranslation(typeof d.text === 'string' ? d.text : '');
      }} else if (d.__aetherBridge === 'selection-labels' && d.labels && typeof d.labels === 'object') {{
        selectionLabels = {{
          copy: typeof d.labels.copy === 'string' ? d.labels.copy : selectionLabels.copy,
          search: typeof d.labels.search === 'string' ? d.labels.search : selectionLabels.search,
          open: typeof d.labels.open === 'string' ? d.labels.open : selectionLabels.open,
          translate: typeof d.labels.translate === 'string' ? d.labels.translate : selectionLabels.translate,
        }};
      }}
    }});
  }}

  const looksLikeUrl = (s) => /^(https?:\/\/\S+|[a-z0-9-]+(\.[a-z0-9-]+)+(\/\S*)?)$/i.test(s.trim());
  const deepActiveElement = () => {{
    let el = document.activeElement;
    while (el && el.shadowRoot && el.shadowRoot.activeElement) {{
      el = el.shadowRoot.activeElement;
    }}
    return el;
  }};
  const isEditableTarget = (node) => {{
    const el = node && node.nodeType === 1 ? node : node && node.parentElement;
    if (!el) return false;
    if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT' || el.isContentEditable) return true;
    return Boolean(el.closest && el.closest('input,textarea,select,[contenteditable=""],[contenteditable="true"],[contenteditable="plaintext-only"]'));
  }};

  const showPill = () => {{
    if (document.fullscreenElement || document.webkitFullscreenElement) {{
      removePill(); return;
    }}
    if (isEditableTarget(deepActiveElement())) {{
      removePill(); return;
    }}
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed || sel.rangeCount === 0) {{ removePill(); return; }}
    if (isEditableTarget(sel.anchorNode) || isEditableTarget(sel.focusNode)) {{
      removePill(); return;
    }}
    const text = sel.toString().trim();
    if (text.length < 2 || text.length > 500) {{ removePill(); return; }}
    const rect = sel.getRangeAt(0).getBoundingClientRect();
    if (!rect || (rect.width === 0 && rect.height === 0)) {{ removePill(); return; }}

    lastText = text;
    removePill();

    host = document.createElement('div');
    host.style.cssText = 'position:fixed;z-index:2147483647;top:0;left:0;pointer-events:none;';
    shadow = host.attachShadow({{ mode: 'closed' }});

    const rawTop = rect.top > 52 ? rect.top - 42 : rect.bottom + 8;
    const top = Math.max(8, Math.min(window.innerHeight - 52, rawTop));
    const left = Math.max(8, Math.min(window.innerWidth - 280, rect.left + rect.width / 2 - 115));

    const wrap = document.createElement('div');
    wrap.style.cssText = `position:fixed;top:${{Math.round(top)}}px;left:${{Math.round(left)}}px;pointer-events:auto;font-family:-apple-system,Segoe UI,Inter,sans-serif;font-size:12px;background:#12151f;color:#e5e7eb;border:1px solid rgba(255,255,255,0.14);border-radius:10px;box-shadow:0 8px 24px rgba(0,0,0,0.45);padding:4px;display:flex;flex-direction:column;gap:4px;max-width:340px;`;

    const row = document.createElement('div');
    row.style.cssText = 'display:flex;align-items:center;gap:2px;';

    const mkBtn = (label, onClick) => {{
      const b = document.createElement('button');
      b.type = 'button';
      b.textContent = label;
      b.style.cssText = 'background:transparent;color:#e5e7eb;border:none;border-radius:7px;padding:5px 9px;cursor:pointer;font-size:12px;font-weight:500;white-space:nowrap;';
      b.onmouseenter = () => {{ b.style.background = 'rgba(255,255,255,0.1)'; }};
      b.onmouseleave = () => {{ b.style.background = 'transparent'; }};
      b.onmousedown = (e) => {{ e.preventDefault(); e.stopPropagation(); onClick(b); }};
      return b;
    }};

    const L = selectionLabels || {{ copy: 'Copy', search: 'Search', open: 'Open', translate: 'Translate' }};
    row.appendChild(mkBtn(L.copy || 'Copy', (b) => {{
      try {{ navigator.clipboard.writeText(lastText); }} catch (_) {{}}
      sendAuthenticated('copy', lastText);
      b.textContent = '✓';
      setTimeout(removePill, 450);
    }}));

    row.appendChild(mkBtn(L.search || 'Search', () => {{
      sendAuthenticated('search', lastText);
      removePill();
    }}));

    if (looksLikeUrl(lastText)) {{
      row.appendChild(mkBtn(L.open || 'Open', () => {{
        sendAuthenticated('open', lastText);
        removePill();
      }}));
    }}

    row.appendChild(mkBtn(L.translate || 'Translate', () => {{
      if (transBox) {{
        transBox.style.display = 'block';
        transBox.textContent = '...';
      }}
      sendAuthenticated('translate', lastText);
    }}));

    transBox = document.createElement('div');
    transBox.style.cssText = 'display:none;padding:6px 8px;border-top:1px solid rgba(255,255,255,0.1);color:#c7d2fe;font-size:12px;line-height:1.4;max-height:140px;overflow:auto;user-select:text;';

    wrap.appendChild(row);
    wrap.appendChild(transBox);
    shadow.appendChild(wrap);
    document.documentElement.appendChild(host);
  }};

  let timer = null;
  const schedule = () => {{ clearTimeout(timer); timer = setTimeout(showPill, 80); }};
  document.addEventListener('mouseup', schedule, true);
  document.addEventListener('keyup', (e) => {{
    if (e.key === 'Escape') {{ removePill(); return; }}
    if (e.shiftKey) schedule();
  }}, true);
  document.addEventListener('copy', () => {{ setTimeout(removePill, 150); }}, true);
  document.addEventListener('selectionchange', () => {{
    if (!host) return;
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed) removePill();
  }}, true);
  document.addEventListener('mousedown', (e) => {{ if (host && e.target !== host) removePill(); }}, true);
  document.addEventListener('fullscreenchange', () => {{
    if (document.fullscreenElement || document.webkitFullscreenElement) removePill();
  }}, true);
  document.addEventListener('webkitfullscreenchange', () => {{
    if (document.fullscreenElement || document.webkitFullscreenElement) removePill();
  }}, true);
  document.addEventListener('scroll', removePill, true);
}})();"#
    )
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
pub(super) fn build_combined_page_bridge_js(token: &str, locale: &LocaleStrings) -> String {
    let sel_js = build_selection_mini_toolbar_js(token, locale);
    let pass_js = build_password_manager_js(token);
    let ms_js = build_media_and_scroll_monitor_js(token);
    format!(
        "(() => {{\n  if (window !== window.top) return;\n  try {{ {}; }} catch (_) {{}}\n  try {{ {}; }} catch (_) {{}}\n  try {{ {}; }} catch (_) {{}}\n}})()",
        sel_js.trim_end_matches(';'),
        pass_js.trim_end_matches(';'),
        ms_js.trim_end_matches(';'),
    )
}
