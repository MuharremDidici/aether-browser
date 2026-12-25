use super::super::AsWebViewRef;
use super::bridge::get_tab_bridge_tokens;

/// Builds the zero-global closed-Shadow-DOM Element Zapper overlay script for a tab,
/// using a dedicated `zapper_token` (scoped strictly to `__aetherZapper`, NEVER the full
/// `inbound_auth` bridge token) and a separate `stop_nonce` for the teardown `CustomEvent`.
///
/// Captures DOM/JS intrinsics upfront and constructs outbound payloads with `Object.create(null)`
/// as defense in depth against late page hooks. Note that because WebView2 `ExecuteScript` runs
/// in the page's main JS world after page scripts execute, `zapper_token` remains strictly
/// scoped to same-origin `__aetherZapper` messages only.
pub(super) fn build_element_zapper_js(zapper_token: &str, stop_nonce: &str) -> String {
    let token_literal = serde_json::to_string(zapper_token).unwrap_or_else(|_| "\"\"".into());
    let stop_literal = serde_json::to_string(stop_nonce).unwrap_or_else(|_| "\"\"".into());
    format!(
        r#"(() => {{
  if (window !== window.top) return;
  const TOKEN = {token_literal};
  const STOP_EVENT = 'aether-zapper-stop-' + {stop_literal};
  const ZAP_SYM = Symbol('aetherZapperHost');
  const jsonStringify = JSON.stringify;
  const objectCreate = Object.create;
  const defineProperty = Object.defineProperty;
  const CustomEventCtor = window.CustomEvent;
  const dispatchEventFn = window.EventTarget && EventTarget.prototype.dispatchEvent;
  const addEventListenerFn = window.EventTarget && EventTarget.prototype.addEventListener;
  const removeEventListenerFn = window.EventTarget && EventTarget.prototype.removeEventListener;
  const attachShadowFn = window.Element && Element.prototype.attachShadow;
  const createElementFn = document.createElement ? document.createElement.bind(document) : null;
  const elementFromPointFn = document.elementFromPoint ? document.elementFromPoint.bind(document) : null;
  const querySelectorAllFn = document.querySelectorAll ? document.querySelectorAll.bind(document) : null;
  const appendChildFn = window.Node && Node.prototype.appendChild;
  const removeChildFn = window.Node && Node.prototype.removeChild;
  const getRectFn = window.Element && Element.prototype.getBoundingClientRect;
  const cssEscapeFn = window.CSS && typeof window.CSS.escape === 'function' ? window.CSS.escape.bind(window.CSS) : null;
  try {{
    if (CustomEventCtor && dispatchEventFn) {{
      dispatchEventFn.call(window, new CustomEventCtor(STOP_EVENT));
    }}
  }} catch (_) {{}}

  const postMsg = window.chrome && window.chrome.webview && window.chrome.webview.postMessage
    ? window.chrome.webview.postMessage.bind(window.chrome.webview)
    : null;
  if (!postMsg || !document.documentElement || !createElementFn || !attachShadowFn || !appendChildFn || !removeChildFn || !elementFromPointFn || !querySelectorAllFn || !getRectFn || !addEventListenerFn || !removeEventListenerFn || !jsonStringify) return;

  const sendZapper = (action, selector, stopped) => {{
    try {{
      const inner = objectCreate(null);
      defineProperty(inner, 'action', {{ value: action, enumerable: true }});
      if (action === 'selected') {{
        defineProperty(inner, 'selector', {{ value: selector, enumerable: true }});
        defineProperty(inner, 'stopped', {{ value: Boolean(stopped), enumerable: true }});
      }}
      const payload = objectCreate(null);
      defineProperty(payload, '__aetherToken', {{ value: TOKEN, enumerable: true }});
      defineProperty(payload, '__aetherZapper', {{ value: inner, enumerable: true }});
      postMsg(jsonStringify(payload));
    }} catch (_) {{}}
  }};

  const host = createElementFn('div');
  host.style.cssText = 'position:fixed;inset:0;z-index:2147483647;pointer-events:none;margin:0;padding:0;';
  const shadow = attachShadowFn.call(host, {{ mode: 'closed' }});

  const box = createElementFn('div');
  box.style.cssText = 'position:fixed;display:none;pointer-events:none;box-sizing:border-box;border:2px solid #818cf8;background:rgba(99,102,241,0.16);border-radius:4px;';
  const label = createElementFn('div');
  label.style.cssText = 'position:fixed;display:none;pointer-events:none;background:#18181b;color:#f4f4f5;font:500 11px/1.35 system-ui,-apple-system,sans-serif;padding:3px 7px;border-radius:4px;border:1px solid rgba(129,140,248,0.55);max-width:340px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;box-shadow:0 4px 14px rgba(0,0,0,0.45);';
  const hud = createElementFn('div');
  hud.style.cssText = 'position:fixed;top:12px;right:12px;pointer-events:auto;background:rgba(24,24,27,0.94);color:#f4f4f5;font:500 12px/1.35 system-ui,-apple-system,sans-serif;padding:6px 10px;border-radius:8px;border:1px solid rgba(255,255,255,0.14);display:flex;align-items:center;gap:8px;box-shadow:0 6px 20px rgba(0,0,0,0.45);';
  const hudText = createElementFn('span');
  hudText.textContent = 'Element Zapper · click element to hide · Esc to exit';
  const doneBtn = createElementFn('button');
  doneBtn.type = 'button';
  doneBtn.textContent = 'Done';
  doneBtn.style.cssText = 'cursor:pointer;background:#4f46e5;color:#fff;border:none;border-radius:5px;padding:3px 8px;font:600 11px/1.3 system-ui,sans-serif;';
  appendChildFn.call(hud, hudText);
  appendChildFn.call(hud, doneBtn);
  appendChildFn.call(shadow, box);
  appendChildFn.call(shadow, label);
  appendChildFn.call(shadow, hud);
  document.documentElement[ZAP_SYM] = host;
  appendChildFn.call(document.documentElement, host);

  const cssEsc = (s) => {{
    if (cssEscapeFn) return cssEscapeFn(s);
    return String(s).replace(/([^a-zA-Z0-9_-])/g, '\\$1');
  }};

  const computeSelector = (target) => {{
    if (!target || target.nodeType !== 1) return '';
    if (target.id && /^[A-Za-z_][A-Za-z0-9_-]*$/.test(target.id)) {{
      const byId = '#' + cssEsc(target.id);
      try {{
        if (querySelectorAllFn(byId).length === 1) return byId;
      }} catch (_) {{}}
    }}
    const parts = [];
    let cur = target;
    let depth = 0;
    while (cur && cur.nodeType === 1 && cur !== document.documentElement && cur !== document.body && depth < 5) {{
      if (cur.id && /^[A-Za-z_][A-Za-z0-9_-]*$/.test(cur.id)) {{
        const byId = '#' + cssEsc(cur.id);
        try {{
          if (querySelectorAllFn(byId).length === 1) {{
            parts.unshift(byId);
            break;
          }}
        }} catch (_) {{}}
      }}
      let seg = cur.tagName.toLowerCase();
      if (cur.classList && cur.classList.length > 0) {{
        const classes = [];
        for (let i = 0; i < cur.classList.length && classes.length < 2; i++) {{
          const c = cur.classList[i];
          if (c && !/^(hover|active|focus|selected|is-|js-)/i.test(c) && !/\d{{4,}}/.test(c)) {{
            classes.push('.' + cssEsc(c));
          }}
        }}
        if (classes.length > 0) seg += classes.join('');
      }}
      const parent = cur.parentElement;
      if (parent) {{
        let sameTag = 0;
        let idx = 0;
        const children = parent.children;
        for (let i = 0; i < children.length; i++) {{
          if (children[i].tagName === cur.tagName) {{
            sameTag++;
            if (children[i] === cur) idx = sameTag;
          }}
        }}
        if (sameTag > 1 && idx > 0) seg += ':nth-of-type(' + idx + ')';
      }}
      parts.unshift(seg);
      const cand = parts.join(' > ');
      try {{
        if (querySelectorAllFn(cand).length === 1) return cand;
      }} catch (_) {{}}
      cur = parent;
      depth++;
    }}
    return parts.join(' > ');
  }};

  let hovered = null;
  const hideHighlight = () => {{
    box.style.display = 'none';
    label.style.display = 'none';
    hovered = null;
  }};

  const highlightTarget = (el) => {{
    if (!el || el === host || el === document.documentElement || el === document.body || el.nodeType !== 1) {{
      hideHighlight();
      return;
    }}
    const r = getRectFn.call(el);
    if (r.width <= 0 || r.height <= 0) {{
      hideHighlight();
      return;
    }}
    hovered = el;
    box.style.display = 'block';
    box.style.left = Math.round(r.left) + 'px';
    box.style.top = Math.round(r.top) + 'px';
    box.style.width = Math.round(r.width) + 'px';
    box.style.height = Math.round(r.height) + 'px';
    const sel = computeSelector(el);
    if (sel) {{
      label.textContent = sel;
      label.style.display = 'block';
      const lx = Math.max(6, Math.min(window.innerWidth - 350, Math.round(r.left)));
      const ly = r.top > 28 ? Math.round(r.top - 24) : Math.min(window.innerHeight - 28, Math.round(r.bottom + 4));
      label.style.left = lx + 'px';
      label.style.top = ly + 'px';
    }} else {{
      label.style.display = 'none';
    }}
  }};

  let cleaned = false;
  const cleanup = (notifyStopped) => {{
    if (cleaned) return;
    cleaned = true;
    removeEventListenerFn.call(document, 'mousemove', onMouseMove, true);
    removeEventListenerFn.call(document, 'click', onClick, true);
    removeEventListenerFn.call(document, 'keydown', onKeyDown, true);
    removeEventListenerFn.call(window, STOP_EVENT, onStopEvent);
    try {{ if (host.parentNode) removeChildFn.call(host.parentNode, host); }} catch (_) {{}}
    try {{ delete document.documentElement[ZAP_SYM]; }} catch (_) {{}}
    if (notifyStopped) {{
      sendZapper('stopped', '', true);
    }}
  }};

  const onStopEvent = () => cleanup(false);

  const onMouseMove = (e) => {{
    if (e.target === host) return;
    const el = elementFromPointFn(e.clientX, e.clientY);
    if (el && el !== hovered) highlightTarget(el);
  }};

  const onClick = (e) => {{
    if (e.target === host) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    const el = elementFromPointFn(e.clientX, e.clientY) || e.target;
    if (!el || el === host || el === document.documentElement || el === document.body) return;
    const selector = computeSelector(el);
    if (!selector) return;
    hideHighlight();
    sendZapper('selected', selector, false);
  }};

  const onKeyDown = (e) => {{
    if (e.key === 'Escape') {{
      e.preventDefault();
      e.stopImmediatePropagation();
      cleanup(true);
    }}
  }};

  addEventListenerFn.call(doneBtn, 'click', (e) => {{
    e.preventDefault();
    e.stopPropagation();
    cleanup(true);
  }});
  addEventListenerFn.call(window, STOP_EVENT, onStopEvent);
  addEventListenerFn.call(document, 'mousemove', onMouseMove, true);
  addEventListenerFn.call(document, 'click', onClick, true);
  addEventListenerFn.call(document, 'keydown', onKeyDown, true);
}})()"#
    )
}

pub(super) fn build_stop_element_zapper_js(stop_nonce: &str) -> String {
    let stop_literal = serde_json::to_string(stop_nonce).unwrap_or_else(|_| "\"\"".into());
    format!(
        r#"(() => {{
  if (window !== window.top) return;
  try {{
    const CustomEventCtor = window.CustomEvent;
    const dispatchEventFn = window.EventTarget && EventTarget.prototype.dispatchEvent;
    if (CustomEventCtor && dispatchEventFn) {{
      dispatchEventFn.call(window, new CustomEventCtor('aether-zapper-stop-' + {stop_literal}));
    }}
  }} catch (_) {{}}
}})()"#
    )
}

/// Injects and activates the Element Zapper overlay script inside the given tab WebView2.
/// Passes ONLY `zapper_inbound_token` (never `inbound_auth`) into page `ExecuteScript`.
pub fn start_element_zapper<W: AsWebViewRef + ?Sized>(webview: &W, tab_id: &str) -> bool {
    let Some(tokens) = get_tab_bridge_tokens(tab_id) else {
        return false;
    };
    let mut js = build_element_zapper_js(&tokens.zapper_inbound_token, &tokens.zapper_stop_nonce);
    let ok = webview.wv_eval(&js).is_ok();
    aether_vault::zeroize_string(&mut js);
    ok
}

/// Tears down the Element Zapper overlay inside the given tab WebView2.
pub fn stop_element_zapper<W: AsWebViewRef + ?Sized>(webview: &W, tab_id: &str) -> bool {
    let Some(tokens) = get_tab_bridge_tokens(tab_id) else {
        return false;
    };
    let js = build_stop_element_zapper_js(&tokens.zapper_stop_nonce);
    webview.wv_eval(&js).is_ok()
}
