use super::super::AsWebViewRef;
use super::bridge::get_tab_bridge_tokens;

/// Builds the zero-global closed-Shadow-DOM Element Zapper overlay script for a tab,
/// using a dedicated `zapper_token` (scoped strictly to `__aetherZapper`, NEVER the full
/// `inbound_auth` bridge token) and a separate `stop_nonce` for the teardown `CustomEvent`.
pub(super) fn build_element_zapper_js(zapper_token: &str, stop_nonce: &str) -> String {
    let token_literal = serde_json::to_string(zapper_token).unwrap_or_else(|_| "\"\"".into());
    let stop_literal = serde_json::to_string(stop_nonce).unwrap_or_else(|_| "\"\"".into());
    format!(
        r#"(() => {{
  if (window !== window.top) return;
  const TOKEN = {token_literal};
  const STOP_EVENT = 'aether-zapper-stop-' + {stop_literal};
  const ZAP_SYM = Symbol('aetherZapperHost');
  try {{ window.dispatchEvent(new CustomEvent(STOP_EVENT)); }} catch (_) {{}}

  const postMsg = window.chrome && window.chrome.webview && window.chrome.webview.postMessage
    ? window.chrome.webview.postMessage.bind(window.chrome.webview)
    : null;
  if (!postMsg || !document.documentElement) return;

  const host = document.createElement('div');
  host.style.cssText = 'position:fixed;inset:0;z-index:2147483647;pointer-events:none;margin:0;padding:0;';
  const shadow = host.attachShadow({{ mode: 'closed' }});

  const box = document.createElement('div');
  box.style.cssText = 'position:fixed;display:none;pointer-events:none;box-sizing:border-box;border:2px solid #818cf8;background:rgba(99,102,241,0.16);border-radius:4px;';
  const label = document.createElement('div');
  label.style.cssText = 'position:fixed;display:none;pointer-events:none;background:#18181b;color:#f4f4f5;font:500 11px/1.35 system-ui,-apple-system,sans-serif;padding:3px 7px;border-radius:4px;border:1px solid rgba(129,140,248,0.55);max-width:340px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;box-shadow:0 4px 14px rgba(0,0,0,0.45);';
  const hud = document.createElement('div');
  hud.style.cssText = 'position:fixed;top:12px;right:12px;pointer-events:auto;background:rgba(24,24,27,0.94);color:#f4f4f5;font:500 12px/1.35 system-ui,-apple-system,sans-serif;padding:6px 10px;border-radius:8px;border:1px solid rgba(255,255,255,0.14);display:flex;align-items:center;gap:8px;box-shadow:0 6px 20px rgba(0,0,0,0.45);';
  const hudText = document.createElement('span');
  hudText.textContent = 'Element Zapper · click element to hide · Esc to exit';
  const doneBtn = document.createElement('button');
  doneBtn.type = 'button';
  doneBtn.textContent = 'Done';
  doneBtn.style.cssText = 'cursor:pointer;background:#4f46e5;color:#fff;border:none;border-radius:5px;padding:3px 8px;font:600 11px/1.3 system-ui,sans-serif;';
  hud.appendChild(hudText);
  hud.appendChild(doneBtn);
  shadow.appendChild(box);
  shadow.appendChild(label);
  shadow.appendChild(hud);
  document.documentElement[ZAP_SYM] = host;
  document.documentElement.appendChild(host);

  const cssEsc = (s) => {{
    if (window.CSS && typeof window.CSS.escape === 'function') return window.CSS.escape(s);
    return String(s).replace(/([^a-zA-Z0-9_-])/g, '\\$1');
  }};

  const computeSelector = (target) => {{
    if (!target || target.nodeType !== 1) return '';
    if (target.id && /^[A-Za-z_][A-Za-z0-9_-]*$/.test(target.id)) {{
      const byId = '#' + cssEsc(target.id);
      try {{
        if (document.querySelectorAll(byId).length === 1) return byId;
      }} catch (_) {{}}
    }}
    const parts = [];
    let cur = target;
    let depth = 0;
    while (cur && cur.nodeType === 1 && cur !== document.documentElement && cur !== document.body && depth < 5) {{
      if (cur.id && /^[A-Za-z_][A-Za-z0-9_-]*$/.test(cur.id)) {{
        const byId = '#' + cssEsc(cur.id);
        try {{
          if (document.querySelectorAll(byId).length === 1) {{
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
        if (document.querySelectorAll(cand).length === 1) return cand;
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
    const r = el.getBoundingClientRect();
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
    document.removeEventListener('mousemove', onMouseMove, true);
    document.removeEventListener('click', onClick, true);
    document.removeEventListener('keydown', onKeyDown, true);
    window.removeEventListener(STOP_EVENT, onStopEvent);
    try {{ if (host.parentNode) host.parentNode.removeChild(host); }} catch (_) {{}}
    try {{ delete document.documentElement[ZAP_SYM]; }} catch (_) {{}}
    if (notifyStopped) {{
      try {{
        postMsg(JSON.stringify({{ __aetherToken: TOKEN, __aetherZapper: {{ action: 'stopped' }} }}));
      }} catch (_) {{}}
    }}
  }};

  const onStopEvent = () => cleanup(false);

  const onMouseMove = (e) => {{
    if (e.target === host) return;
    const el = document.elementFromPoint(e.clientX, e.clientY);
    if (el && el !== hovered) highlightTarget(el);
  }};

  const onClick = (e) => {{
    if (e.target === host) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    const el = document.elementFromPoint(e.clientX, e.clientY) || e.target;
    if (!el || el === host || el === document.documentElement || el === document.body) return;
    const selector = computeSelector(el);
    if (!selector) return;
    hideHighlight();
    try {{
      postMsg(JSON.stringify({{
        __aetherToken: TOKEN,
        __aetherZapper: {{ action: 'selected', selector, stopped: false }}
      }}));
    }} catch (_) {{}}
  }};

  const onKeyDown = (e) => {{
    if (e.key === 'Escape') {{
      e.preventDefault();
      e.stopImmediatePropagation();
      cleanup(true);
    }}
  }};

  doneBtn.addEventListener('click', (e) => {{
    e.preventDefault();
    e.stopPropagation();
    cleanup(true);
  }});
  window.addEventListener(STOP_EVENT, onStopEvent);
  document.addEventListener('mousemove', onMouseMove, true);
  document.addEventListener('click', onClick, true);
  document.addEventListener('keydown', onKeyDown, true);
}})()"#
    )
}

pub(super) fn build_stop_element_zapper_js(stop_nonce: &str) -> String {
    let stop_literal = serde_json::to_string(stop_nonce).unwrap_or_else(|_| "\"\"".into());
    format!(
        r#"(() => {{
  if (window !== window.top) return;
  try {{ window.dispatchEvent(new CustomEvent('aether-zapper-stop-' + {stop_literal})); }} catch (_) {{}}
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
