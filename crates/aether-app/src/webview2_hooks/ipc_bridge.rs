use super::AsWebViewRef;
#[cfg(target_os = "windows")]
use crate::app_runtime::LocaleStrings;
use serde_json::{json, Value};

/// Validates that a WebMessage's authoritative `args.Source()` URL is an `http://` or `https://`
/// document whose canonical origin exactly matches the payload's claimed `origin`, returning the
/// authoritative canonical origin (never blindly trusting JSON `origin`).
pub(crate) fn verify_webmessage_origin(source_url: &str, claimed_origin: &str) -> Option<String> {
    let source_parsed = url::Url::parse(source_url.trim()).ok()?;
    if !matches!(source_parsed.scheme(), "http" | "https")
        || source_parsed.host_str().is_none_or(str::is_empty)
    {
        return None;
    }
    let source_origin = source_parsed.origin().ascii_serialization();
    if source_origin.is_empty() || source_origin == "null" {
        return None;
    }
    let claimed_parsed = url::Url::parse(claimed_origin.trim()).ok()?;
    if !matches!(claimed_parsed.scheme(), "http" | "https")
        || claimed_parsed.host_str().is_none_or(str::is_empty)
    {
        return None;
    }
    let claimed_canon = claimed_parsed.origin().ascii_serialization();
    if source_origin != claimed_canon {
        return None;
    }
    Some(source_origin)
}

/// Constant-time comparison for the per-tab CSPRNG WebMessage authentication token.
pub(crate) fn verify_webmessage_token(actual: &str, expected: &str) -> bool {
    !expected.is_empty()
        && aether_core::sync::constant_time_eq(actual.as_bytes(), expected.as_bytes())
}

/// Structured inline autofill trigger request posted by the closed Shadow-DOM autofill pill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineAutofillRequest {
    pub origin: String,
    pub kind: String,
}

/// Validates and parses an `inline_autofill_request` WebMessage payload.
pub fn parse_inline_autofill_request(val: &Value) -> Option<InlineAutofillRequest> {
    if val.get("type").and_then(|v| v.as_str()) != Some("inline_autofill_request") {
        return None;
    }
    let origin = val
        .get("origin")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"))?
        .to_string();
    let kind = val.get("kind").and_then(|v| v.as_str())?;
    if !matches!(kind, "password" | "card" | "address") {
        return None;
    }
    Some(InlineAutofillRequest {
        origin,
        kind: kind.to_string(),
    })
}

#[cfg(target_os = "windows")]
const MAX_SELECTION_TEXT_LEN: usize = 8192;

/// Formats a zero-parse WebView2 response envelope `{"t":"res","id":id,"ok":ok,"p":payload}`.
pub fn format_ipc_response_json(id: &str, ok: bool, payload: &Value) -> String {
    json!({
        "t": "res",
        "id": id,
        "ok": ok,
        "p": payload,
    })
    .to_string()
}

/// Formats a zero-parse WebView2 push event envelope `{"t":"ev","ch":channel,"p":payload}`.
pub fn format_ipc_event_json(channel: &str, payload: &Value) -> String {
    json!({
        "t": "ev",
        "ch": channel,
        "p": payload,
    })
    .to_string()
}

/// Posts a structured event envelope (`{"t":"ev","ch":channel,"p":payload}`) via
/// `ICoreWebView2::PostWebMessageAsJson`. Returns `false` on non-Windows or error.
pub fn post_chrome_event<W: AsWebViewRef + ?Sized>(
    webview: &W,
    channel: &str,
    payload: &Value,
) -> bool {
    let json_str = format_ipc_event_json(channel, payload);
    post_chrome_json(webview, &json_str)
}

#[cfg(target_os = "windows")]
mod imp {
    use super::super::AsWebViewRef;
    use super::{
        parse_inline_autofill_request, verify_webmessage_origin, verify_webmessage_token,
        LocaleStrings, MAX_SELECTION_TEXT_LEN,
    };
    use crate::events::UserEvent;
    use serde_json::Value;
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};
    use tao::event_loop::EventLoopProxy;
    use tao::window::WindowId;
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
    use webview2_com::{take_pwstr, WebMessageReceivedEventHandler};
    use windows::core::{HSTRING, PWSTR};
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
    };

    static TAB_BRIDGE_TOKENS: LazyLock<Mutex<HashMap<String, String>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));

    pub fn cleanup_tab_bridge_token(tab_id: &str) {
        if let Ok(mut map) = TAB_BRIDGE_TOKENS.lock() {
            map.remove(tab_id);
        }
    }

    /// Posts a JSON string directly to a WebView2 page via `ICoreWebView2::PostWebMessageAsJson`.
    /// Returns `false` on non-Windows or if `CoreWebView2` / `PostWebMessageAsJson` fails.
    pub fn post_chrome_json<W: AsWebViewRef + ?Sized>(webview: &W, json: &str) -> bool {
        // SAFETY: Invokes COM `ICoreWebView2::PostWebMessageAsJson` on the live UI STA WebView2 instance.
        unsafe {
            let Some(core) = webview.wv_core() else {
                return false;
            };
            let json_h = HSTRING::from(json);
            core.PostWebMessageAsJson(&json_h).is_ok()
        }
    }

    /// Writes UTF-16 text to the Windows clipboard, properly freeing `HGLOBAL` on any error.
    pub fn write_text_to_clipboard(text: &str) -> bool {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0);
        // SAFETY: Standard Win32 clipboard ownership sequence; `GlobalAlloc` memory is filled within
        // its exact allocated `byte_len`, unlocked before transfer to `SetClipboardData`, and freed
        // on every error path before `CloseClipboard`.
        unsafe {
            if OpenClipboard(None).is_err() {
                return false;
            }
            let _ = EmptyClipboard();
            let byte_len = wide.len() * std::mem::size_of::<u16>();
            let mut ok = false;
            if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) {
                let ptr = GlobalLock(hmem) as *mut u16;
                if ptr.is_null() {
                    let _ = GlobalFree(Some(hmem));
                } else {
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                    let _ = GlobalUnlock(hmem);
                    // CF_UNICODETEXT = 13; on success Windows owns hmem, on failure we must free it
                    if SetClipboardData(13, Some(HANDLE(hmem.0))).is_ok() {
                        ok = true;
                    } else {
                        let _ = GlobalFree(Some(hmem));
                    }
                }
            }
            let _ = CloseClipboard();
            ok
        }
    }

    /// Returns the bounded prefix of `units` up to the first NUL or `max_units` / `byte_size / 2`.
    pub(super) fn bounded_utf16_nul_slice(
        units: &[u16],
        byte_size: usize,
        max_units: usize,
    ) -> &[u16] {
        let cap = (byte_size / std::mem::size_of::<u16>())
            .min(max_units)
            .min(units.len());
        let mut len = 0usize;
        while len < cap && units[len] != 0 {
            len += 1;
        }
        &units[..len]
    }

    /// Reads bounded `CF_UNICODETEXT` from an already-open Windows clipboard.
    ///
    /// # Safety
    /// Caller must hold the Win32 clipboard open via `OpenClipboard` on the current thread.
    unsafe fn read_open_clipboard_text() -> Option<String> {
        const CF_UNICODETEXT: u32 = 13;
        const MAX_U16_UNITS: usize = 1024 * 1024;
        let Ok(handle) = GetClipboardData(CF_UNICODETEXT) else {
            return None;
        };
        let hmem = windows::Win32::Foundation::HGLOBAL(handle.0);
        let byte_size = GlobalSize(hmem);
        let max_units = (byte_size / std::mem::size_of::<u16>()).min(MAX_U16_UNITS);
        if max_units == 0 {
            return None;
        }
        let ptr = GlobalLock(hmem) as *const u16;
        if ptr.is_null() {
            return None;
        }
        let raw_units = std::slice::from_raw_parts(ptr, max_units);
        let nul_bounded = bounded_utf16_nul_slice(raw_units, byte_size, MAX_U16_UNITS);
        let text = String::from_utf16_lossy(nul_bounded);
        let _ = GlobalUnlock(hmem);
        Some(text)
    }

    /// Reads UTF-16 text (`CF_UNICODETEXT`) from the Windows clipboard, bounded by `GlobalSize` and 1M UTF-16 code units.
    pub fn read_text_from_clipboard() -> Option<String> {
        // SAFETY: Pairs `OpenClipboard(None)` with `CloseClipboard()` before returning.
        unsafe {
            if OpenClipboard(None).is_err() {
                return None;
            }
            let result = read_open_clipboard_text();
            let _ = CloseClipboard();
            result
        }
    }

    /// Clears the Windows clipboard (`EmptyClipboard`) only if its `CF_UNICODETEXT` matches `expected`.
    /// Opens the clipboard once so the read-compare-empty sequence is atomic against other clipboard writers.
    pub fn clear_clipboard_if_matches(expected: &str) -> bool {
        if expected.is_empty() {
            return false;
        }
        // SAFETY: Pairs `OpenClipboard(None)` with `CloseClipboard()` while reading and conditionally clearing.
        unsafe {
            if OpenClipboard(None).is_err() {
                return false;
            }
            let cleared = match read_open_clipboard_text() {
                Some(current) if current == expected => EmptyClipboard().is_ok(),
                _ => false,
            };
            let _ = CloseClipboard();
            cleared
        }
    }

    /// Pastes clipboard text into the active focused element of `webview` via CDP `Input.insertText`,
    /// falling back to direct activeElement insertion for inputs, textareas, and contentEditable nodes.
    pub fn paste_text_in_tab<W: AsWebViewRef + ?Sized>(webview: &W) {
        let Some(text) = read_text_from_clipboard() else {
            return;
        };
        if text.is_empty() {
            return;
        }
        // SAFETY: Invokes COM `ICoreWebView2::CallDevToolsProtocolMethod` with a valid UTF-16 JSON payload.
        let cdp_ok = unsafe {
            if let Some(core) = webview.wv_core() {
                let params_json = serde_json::json!({ "text": text }).to_string();
                let params_h = HSTRING::from(params_json);
                core.CallDevToolsProtocolMethod(
                    windows::core::w!("Input.insertText"),
                    &params_h,
                    None,
                )
                .is_ok()
            } else {
                false
            }
        };
        if !cdp_ok {
            let text_literal = serde_json::to_string(&text).unwrap_or_else(|_| "\"\"".into());
            let js = format!(
                r#"(() => {{
  const text = {text_literal};
  const el = document.activeElement;
  if (!el) return;
  if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') {{
    const s = typeof el.selectionStart === 'number' ? el.selectionStart : el.value.length;
    const e = typeof el.selectionEnd === 'number' ? el.selectionEnd : s;
    const next = el.value.slice(0, s) + text + el.value.slice(e);
    const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    const desc = Object.getOwnPropertyDescriptor(proto, 'value');
    if (desc && desc.set) desc.set.call(el, next);
    else el.value = next;
    try {{ el.setSelectionRange(s + text.length, s + text.length); }} catch (_) {{}}
    el.dispatchEvent(new Event('input', {{ bubbles: true }}));
  }} else if (el.isContentEditable) {{
    document.execCommand('insertText', false, text);
  }}
}})()"#
            );
            let _ = webview.wv_eval(&js);
        }
    }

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

    /// Builds the zero-global closed-Shadow-DOM Element Zapper overlay script for a tab.
    pub(super) fn build_element_zapper_js(token: &str) -> String {
        let token_literal = serde_json::to_string(token).unwrap_or_else(|_| "\"\"".into());
        format!(
            r#"(() => {{
  if (window !== window.top) return;
  const TOKEN = {token_literal};
  const STOP_EVENT = 'aether-zapper-stop-' + TOKEN;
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

    pub(super) fn build_stop_element_zapper_js(token: &str) -> String {
        let token_literal = serde_json::to_string(token).unwrap_or_else(|_| "\"\"".into());
        format!(
            r#"(() => {{
  if (window !== window.top) return;
  try {{ window.dispatchEvent(new CustomEvent('aether-zapper-stop-' + {token_literal})); }} catch (_) {{}}
}})()"#
        )
    }

    /// Injects and activates the Element Zapper overlay script inside the given tab WebView2.
    pub fn start_element_zapper<W: AsWebViewRef + ?Sized>(webview: &W, tab_id: &str) -> bool {
        let Some(token) = TAB_BRIDGE_TOKENS
            .lock()
            .ok()
            .and_then(|map| map.get(tab_id).cloned())
        else {
            return false;
        };
        let js = build_element_zapper_js(&token);
        webview.wv_eval(&js).is_ok()
    }

    /// Tears down the Element Zapper overlay inside the given tab WebView2.
    pub fn stop_element_zapper<W: AsWebViewRef + ?Sized>(webview: &W, tab_id: &str) -> bool {
        let Some(token) = TAB_BRIDGE_TOKENS
            .lock()
            .ok()
            .and_then(|map| map.get(tab_id).cloned())
        else {
            return false;
        };
        let js = build_stop_element_zapper_js(&token);
        webview.wv_eval(&js).is_ok()
    }

    /// Builds the top-frame Password Manager & Autofill detector script using the same
    /// closure-scoped per-tab CSPRNG `TOKEN_JSON` (never exposed on `window`), including
    /// a closed Shadow-DOM inline autofill trigger pill for focused password, card, and address inputs.
    pub(super) fn build_password_manager_js(token: &str) -> String {
        let token_literal = serde_json::to_string(&format!("\"{token}\""))
            .unwrap_or_else(|_| "\"\\\"\\\"\"".into());
        format!(
            r#"(() => {{
  if (window !== window.top) return;
  const TOKEN_JSON = {token_literal};
  const postMsg = window.chrome && window.chrome.webview && window.chrome.webview.postMessage
    ? window.chrome.webview.postMessage.bind(window.chrome.webview)
    : null;
  const jsonStringify = JSON.stringify;
  const strFn = String;
  const strSlice = String.prototype.slice;

  const isVisible = (el) => {{
    if (!el || el.disabled) return false;
    const style = window.getComputedStyle(el);
    if (!style || style.display === 'none' || style.visibility === 'hidden') return false;
    const r = el.getBoundingClientRect();
    return r.width > 4 && r.height > 4;
  }};

  const collectInputs = (root, extraRoot) => {{
    const res = [];
    const seen = new Set();
    const addFrom = (node) => {{
      if (!node || !node.querySelectorAll) return;
      const direct = node.querySelectorAll('input');
      for (let i = 0; i < direct.length; i++) {{
        if (!seen.has(direct[i])) {{
          seen.add(direct[i]);
          res.push(direct[i]);
        }}
      }}
    }};
    addFrom(root || document);
    if (extraRoot && extraRoot !== root) addFrom(extraRoot);
    return res;
  }};

  const trackedPasswordInputs = new WeakSet();
  let lastPassEl = null;
  const isPasswordInput = (el) => {{
    if (!el || el.tagName !== 'INPUT') return false;
    const t = (el.type || '').toLowerCase();
    if (t === 'password') {{
      trackedPasswordInputs.add(el);
      lastPassEl = el;
      return true;
    }}
    return trackedPasswordInputs.has(el);
  }};

  // Layout-free password input presence check (never triggers getComputedStyle / getBoundingClientRect).
  const hasPasswordInputCandidate = (root) => {{
    const scope = (root && root.querySelectorAll) ? root : document;
    if (!scope || !scope.querySelectorAll) return false;
    const list = scope.querySelectorAll('input[type="password"]');
    for (let i = 0; i < list.length; i++) {{
      const p = list[i];
      trackedPasswordInputs.add(p);
      lastPassEl = p;
      if (!p.disabled && !p.hidden && p.getAttribute('aria-hidden') !== 'true') return true;
    }}
    return false;
  }};

  const hasVisiblePasswordInput = (root) => {{
    const scope = (root && root.querySelectorAll) ? root : document;
    if (!scope || !scope.querySelectorAll) return false;
    const list = scope.querySelectorAll('input[type="password"]');
    for (let i = 0; i < list.length; i++) {{
      trackedPasswordInputs.add(list[i]);
      lastPassEl = list[i];
      if (isVisible(list[i])) return true;
    }}
    return false;
  }};

  const isUsernameLike = (el) => {{
    if (!el || el.tagName !== 'INPUT') return false;
    if (trackedPasswordInputs.has(el)) return false;
    const t = (el.type || 'text').toLowerCase();
    if (t === 'email') return true;
    if (t !== 'text' && t !== 'tel' && t !== 'url') return false;
    const ac = (el.getAttribute('autocomplete') || '').toLowerCase();
    if (ac.includes('username') || ac.includes('email')) return true;
    const hint = `${{el.name || ''}} ${{el.id || ''}} ${{el.placeholder || ''}} ${{el.getAttribute('aria-label') || ''}}`.toLowerCase();
    return /(user|email|e-mail|mail|login|account|nick|handle|kullanici|eposta|hesap|telefon|phone|mobile|numara)/i.test(hint);
  }};

  let lastUser = '';
  let lastPass = '';
  let passEditedByUser = false;
  let lastSubmitSig = '';
  let lastSubmitAt = 0;
  let lastDetectedHref = '';
  let lastFormPresent = false;
  let lastFocusNotifyAt = 0;

  const encodeField = (val, maxLen) => {{
    const s = strSlice.call(strFn(val || ''), 0, maxLen);
    return jsonStringify(s);
  }};

  const sendSimple = (kind) => {{
    if (!postMsg || !TOKEN_JSON) return;
    if (location.protocol !== 'http:' && location.protocol !== 'https:') return;
    const originEnc = encodeField(location.origin, 256);
    if (typeof originEnc !== 'string') return;
    postMsg('{{"__aetherToken":' + TOKEN_JSON + ',"__aetherPassword":"' + kind + '","origin":' + originEnc + '}}');
  }};

  const sendSubmitted = (username, password) => {{
    if (!postMsg || !TOKEN_JSON || !password) return;
    if (location.protocol !== 'http:' && location.protocol !== 'https:') return;
    const sig = location.origin + '\0' + username + '\0' + password;
    const now = Date.now();
    if (sig === lastSubmitSig && now - lastSubmitAt < 1500) return;
    lastSubmitSig = sig;
    lastSubmitAt = now;
    passEditedByUser = false;
    const originEnc = encodeField(location.origin, 256);
    const titleEnc = encodeField(document.title || '', 256);
    const userEnc = encodeField(username, 256);
    const passEnc = encodeField(password, 512);
    if (
      typeof originEnc !== 'string' ||
      typeof titleEnc !== 'string' ||
      typeof userEnc !== 'string' ||
      typeof passEnc !== 'string'
    ) return;
    postMsg(
      '{{"__aetherToken":' + TOKEN_JSON +
      ',"__aetherPassword":"submitted","origin":' + originEnc +
      ',"title":' + titleEnc +
      ',"username":' + userEnc +
      ',"password":' + passEnc + '}}'
    );
  }};

  const extractCredentials = (rootEl) => {{
    const extraRoot = (lastPassEl && lastPassEl.isConnected && lastPassEl.getRootNode)
      ? lastPassEl.getRootNode()
      : null;
    const inputs = collectInputs(rootEl || document, extraRoot);
    const allDocInputs = rootEl ? collectInputs(document, extraRoot) : inputs;
    let passEl = inputs.find((el) => isPasswordInput(el) && el.value) ||
      allDocInputs.find((el) => isPasswordInput(el) && el.value);
    if (!passEl && lastPassEl && lastPassEl.isConnected && isPasswordInput(lastPassEl) && lastPassEl.value) {{
      passEl = lastPassEl;
    }}
    const password = (passEl && passEl.value) ? passEl.value : (passEditedByUser ? lastPass : '');
    let username = '';
    if (passEl) {{
      const pool = passEl.form
        ? collectInputs(passEl.form, extraRoot)
        : allDocInputs;
      const userEl = pool.find((el) => isUsernameLike(el) && el.value && el.value.trim());
      if (userEl) {{
        username = userEl.value.trim();
      }} else {{
        const pIdx = pool.indexOf(passEl);
        for (let i = pIdx - 1; i >= 0; i--) {{
          if (isPasswordInput(pool[i])) continue;
          const t = (pool[i].type || 'text').toLowerCase();
          if ((t === 'text' || t === 'email' || t === 'tel') && pool[i].value && pool[i].value.trim()) {{
            username = pool[i].value.trim();
            break;
          }}
        }}
      }}
    }}
    if (!username && lastUser) username = lastUser;
    return {{ username, password }};
  }};

  const isSubmitControl = (btn) => {{
    if (!btn) return false;
    if (btn.tagName === 'INPUT') {{
      return (btn.type || '').toLowerCase() === 'submit';
    }}
    if (btn.tagName === 'BUTTON') {{
      const typeAttr = (btn.getAttribute('type') || '').toLowerCase();
      if (typeAttr === 'submit') return true;
      if (typeAttr === 'button' || typeAttr === 'reset') return false;
      return !!(btn.form || (btn.closest && btn.closest('form')));
    }}
    return false;
  }};

  document.addEventListener('input', (e) => {{
    const el = (e.composedPath && e.composedPath()[0]) || e.target;
    if (!el || el.tagName !== 'INPUT') return;
    if (isPasswordInput(el)) {{
      if (e.isTrusted) {{
        lastPass = el.value || '';
        passEditedByUser = lastPass.length > 0;
      }}
    }} else if (isUsernameLike(el)) {{
      if (el.value && el.value.trim()) lastUser = el.value.trim();
    }}
  }}, true);

  document.addEventListener('change', (e) => {{
    const el = (e.composedPath && e.composedPath()[0]) || e.target;
    if (!el || el.tagName !== 'INPUT') return;
    if (isPasswordInput(el)) {{
      if (e.isTrusted && el.value) {{
        lastPass = el.value;
        passEditedByUser = true;
      }}
    }} else if (isUsernameLike(el)) {{
      if (el.value && el.value.trim()) lastUser = el.value.trim();
    }}
  }}, true);

  document.addEventListener('submit', (e) => {{
    if (!e.isTrusted) return;
    const {{ username, password }} = extractCredentials(e.target);
    if (password) sendSubmitted(username, password);
    else passEditedByUser = false;
  }}, true);

  document.addEventListener('keydown', (e) => {{
    if (!e.isTrusted) return;
    const el = (e.composedPath && e.composedPath()[0]) || e.target;
    if (e.key === 'Enter' && isPasswordInput(el) && el.value) {{
      const {{ username, password }} = extractCredentials(el.form || document);
      if (password) sendSubmitted(username, password);
    }}
  }}, true);

  document.addEventListener('click', (e) => {{
    if (!e.isTrusted) return;
    const btn = e.target && e.target.closest ? e.target.closest('button, input[type="submit"]') : null;
    if (!isSubmitControl(btn)) return;
    const scope = btn.form || (btn.closest ? btn.closest('form') : null) || document;
    const {{ username, password }} = extractCredentials(scope);
    if (password && passEditedByUser) {{
      sendSubmitted(username, password);
    }}
  }}, true);

  window.addEventListener('pagehide', () => {{
    if (passEditedByUser && lastPass) {{
      sendSubmitted(lastUser, lastPass);
    }} else {{
      passEditedByUser = false;
    }}
  }}, true);

  let pillHost = null;
  let pillShadow = null;
  let pillTarget = null;
  let pillRafId = 0;

  const removeAutofillPill = () => {{
    if (pillRafId) {{
      cancelAnimationFrame(pillRafId);
      pillRafId = 0;
    }}
    if (pillHost && pillHost.parentNode) pillHost.parentNode.removeChild(pillHost);
    pillHost = null;
    pillShadow = null;
    pillTarget = null;
  }};

  // Pure DOM/attribute classification — zero getComputedStyle / getBoundingClientRect on focusin!
  const classifyAutofillKind = (el) => {{
    if (!el || (el.tagName !== 'INPUT' && el.tagName !== 'SELECT')) return null;
    if (el.disabled || el.readOnly || el.hidden) return null;
    const t = (el.type || 'text').toLowerCase();
    if (el.tagName === 'INPUT' && (t === 'hidden' || t === 'submit' || t === 'button' || t === 'reset' || t === 'checkbox' || t === 'radio' || t === 'file' || t === 'search')) return null;
    if (isPasswordInput(el)) return 'password';
    const ac = (el.getAttribute('autocomplete') || '').toLowerCase();
    const hint = `${{el.name || ''}} ${{el.id || ''}} ${{el.placeholder || ''}} ${{el.getAttribute('aria-label') || ''}}`.toLowerCase();
    if (t === 'email' || ac.includes('username') || isUsernameLike(el)) {{
      const rootNode = el.getRootNode ? el.getRootNode() : document;
      const hasPassCandidate = lastFormPresent
        || (el.form && hasPasswordInputCandidate(el.form))
        || hasPasswordInputCandidate(rootNode)
        || (rootNode !== document && hasPasswordInputCandidate(document))
        || Boolean(lastPassEl && lastPassEl.isConnected && !lastPassEl.disabled && !lastPassEl.hidden && isPasswordInput(lastPassEl));
      if (hasPassCandidate) return 'password';
    }}
    if (/\bcc-(?:name|number|exp|exp-month|exp-year|csc|type)\b/.test(ac)
      || /(card.?number|cc.?num|credit.?card|debit.?card|cardholder|cvv|cvc|csc|expir|cc-exp|kart.?no|son.?kullanma)/i.test(hint)) {{
      return 'card';
    }}
    if (/\b(street-address|address-line[12]|postal-code|country|address-level[12]|given-name|family-name|organization)\b/.test(ac)
      || /(street|address|addr1|postal|zip.?code|postcode|city|state|province|country|adres|posta.?kodu|sehir)/i.test(hint)) {{
      return 'address';
    }}
    return null;
  }};

  const sendInlineAutofillRequest = (kind, el) => {{
    if (!postMsg || !TOKEN_JSON) return;
    if (location.protocol !== 'http:' && location.protocol !== 'https:') return;
    if (kind !== 'password' && kind !== 'card' && kind !== 'address') return;
    const originEnc = encodeField(location.origin, 256);
    if (typeof originEnc !== 'string') return;
    const r = el && el.getBoundingClientRect ? el.getBoundingClientRect() : {{ left: 0, bottom: 0, width: 0, height: 0 }};
    postMsg(
      '{{"__aetherToken":' + TOKEN_JSON +
      ',"type":"inline_autofill_request","origin":' + originEnc +
      ',"kind":"' + kind +
      '","rect":{{"x":' + Math.round(r.left) +
      ',"y":' + Math.round(r.bottom) +
      ',"width":' + Math.round(r.width) +
      ',"height":' + Math.round(r.height) + '}}}}'
    );
  }};

  const mountAutofillPill = (el, kind) => {{
    if (!el || !el.isConnected || !kind) {{ removeAutofillPill(); return; }}
    if (location.protocol !== 'http:' && location.protocol !== 'https:') return;
    if (document.fullscreenElement || document.webkitFullscreenElement) {{ removeAutofillPill(); return; }}
    const style = window.getComputedStyle(el);
    if (!style || style.display === 'none' || style.visibility === 'hidden') {{ removeAutofillPill(); return; }}
    const r = el.getBoundingClientRect();
    if (!r || r.width < 24 || r.height < 12) {{ removeAutofillPill(); return; }}

    removeAutofillPill();
    pillTarget = el;
    pillHost = document.createElement('div');
    pillHost.style.cssText = 'position:fixed;z-index:2147483647;top:0;left:0;pointer-events:none;';
    pillShadow = pillHost.attachShadow({{ mode: 'closed' }});

    const pillWidth = 86;
    const pillHeight = 24;
    const top = Math.max(4, Math.min(window.innerHeight - pillHeight - 4, r.top + (r.height - pillHeight) / 2));
    const left = Math.max(4, Math.min(window.innerWidth - pillWidth - 4, r.right - pillWidth - 6));

    const btn = document.createElement('button');
    btn.type = 'button';
    btn.textContent = kind === 'card' ? 'Card' : (kind === 'address' ? 'Address' : 'Autofill');
    btn.setAttribute('aria-label', 'Aether Autofill');
    btn.style.cssText = `position:fixed;top:${{Math.round(top)}}px;left:${{Math.round(left)}}px;height:${{pillHeight}}px;min-width:64px;padding:0 10px;pointer-events:auto;border-radius:9999px;border:1px solid rgba(129,140,248,0.45);background:rgba(18,21,31,0.94);color:#e0e7ff;font-family:-apple-system,Segoe UI,Inter,sans-serif;font-size:11px;font-weight:600;line-height:22px;cursor:pointer;box-shadow:0 4px 12px rgba(0,0,0,0.35);display:inline-flex;align-items:center;justify-content:center;`;
    btn.onmouseenter = () => {{ btn.style.background = 'rgba(49,46,129,0.96)'; }};
    btn.onmouseleave = () => {{ btn.style.background = 'rgba(18,21,31,0.94)'; }};
    btn.onmousedown = (ev) => {{
      ev.preventDefault();
      ev.stopPropagation();
      sendInlineAutofillRequest(kind, el);
    }};

    pillShadow.appendChild(btn);
    (document.documentElement || document.body).appendChild(pillHost);
  }};

  const showAutofillPill = (el, kind) => {{
    removeAutofillPill();
    if (!el || !kind) return;
    if (location.protocol !== 'http:' && location.protocol !== 'https:') return;
    pillTarget = el;
    // Defer layout reads (getComputedStyle / getBoundingClientRect) to the next animation frame
    // so focusin never forces synchronous style/layout reflow.
    pillRafId = requestAnimationFrame(() => {{
      pillRafId = 0;
      if (pillTarget !== el || !el.isConnected) return;
      mountAutofillPill(el, kind);
    }});
  }};

  document.addEventListener('focusin', (e) => {{
    if (!e.isTrusted) return;
    const el = (e.composedPath && e.composedPath()[0]) || e.target;
    const kind = classifyAutofillKind(el);
    if (!kind) {{
      removeAutofillPill();
      return;
    }}
    showAutofillPill(el, kind);
    if (kind !== 'password') return;
    if (location.protocol === 'http:' || location.protocol === 'https:') {{
      lastDetectedHref = location.href;
      lastFormPresent = true;
    }}
    const now = Date.now();
    if (now - lastFocusNotifyAt > 1200) {{
      lastFocusNotifyAt = now;
      sendSimple('field-focused');
    }}
  }}, true);

  document.addEventListener('focusout', () => {{
    setTimeout(() => {{
      const active = document.activeElement;
      if (!active || active !== pillTarget) {{
        removeAutofillPill();
      }}
    }}, 40);
  }}, true);
  window.addEventListener('scroll', removeAutofillPill, true);
  window.addEventListener('resize', removeAutofillPill, true);
  document.addEventListener('keydown', (e) => {{ if (e.key === 'Escape') removeAutofillPill(); }}, true);

  const scanForPasswordForm = () => {{
    if (location.protocol !== 'http:' && location.protocol !== 'https:') return;
    const href = location.href;
    const hasPass = hasVisiblePasswordInput(document)
      || Boolean(lastPassEl && lastPassEl.isConnected && isPasswordInput(lastPassEl) && isVisible(lastPassEl));
    if (!hasPass) {{
      lastFormPresent = false;
      return;
    }}
    if (lastDetectedHref === href && lastFormPresent) return;
    lastDetectedHref = href;
    lastFormPresent = true;
    sendSimple('form-detected');
  }};

  const onSpaNavigate = () => {{
    if (passEditedByUser && lastPass) {{
      sendSubmitted(lastUser, lastPass);
    }} else {{
      passEditedByUser = false;
    }}
    lastDetectedHref = '';
    lastFormPresent = false;
    setTimeout(scanForPasswordForm, 80);
  }};

  try {{
    const origPush = history.pushState;
    if (typeof origPush === 'function') {{
      history.pushState = function (...args) {{
        const ret = origPush.apply(this, args);
        onSpaNavigate();
        return ret;
      }};
    }}
    const origReplace = history.replaceState;
    if (typeof origReplace === 'function') {{
      history.replaceState = function (...args) {{
        const ret = origReplace.apply(this, args);
        onSpaNavigate();
        return ret;
      }};
    }}
  }} catch (_) {{}}
  window.addEventListener('popstate', onSpaNavigate);
  window.addEventListener('hashchange', onSpaNavigate);

  if (document.readyState === 'loading') {{
    document.addEventListener('DOMContentLoaded', scanForPasswordForm, {{ once: true }});
  }} else {{
    scanForPasswordForm();
  }}
}})()"#
        )
    }

    /// Builds the Floating Selection Mini-Toolbar script with a closure-scoped per-tab CSPRNG
    /// authentication token (NEVER exposed on `window`, preventing untrusted page JS from spoofing
    /// `window.chrome.webview.postMessage`!).
    pub(super) fn build_selection_mini_toolbar_js(token: &str, locale: &LocaleStrings) -> String {
        let token_literal = serde_json::to_string(&format!("\"{token}\""))
            .unwrap_or_else(|_| "\"\\\"\\\"\"".into());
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
        let token_literal = serde_json::to_string(&format!("\"{token}\""))
            .unwrap_or_else(|_| "\"\\\"\\\"\"".into());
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

    /// Registers the per-tab page WebMessage bridge script and authenticated COM message handler.
    ///
    /// # Safety
    /// Must be called on the WebView2 UI STA thread with a valid `ICoreWebView2` interface pointer.
    pub(in crate::webview2_hooks) unsafe fn attach_page_webmessage_bridge(
        core: &ICoreWebView2,
        tab_id: &str,
        window_id: WindowId,
        locale: &LocaleStrings,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let auth_token = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        if let Ok(mut map) = TAB_BRIDGE_TOKENS.lock() {
            map.insert(tab_id.to_string(), auth_token.clone());
        }
        let combined_js = build_combined_page_bridge_js(&auth_token, locale);
        let _ = core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(combined_js), None);

        let tab_id_msg = tab_id.to_string();
        let expected_token = auth_token;
        let msg_handler = WebMessageReceivedEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut source_raw = PWSTR::null();
            if args.Source(&mut source_raw).is_err() {
                return Ok(());
            }
            let source_url = take_pwstr(source_raw);
            if source_url.is_empty()
                || super::super::navigation_gate::is_chrome_scheme_uri(&source_url)
            {
                return Ok(());
            }
            let mut raw = PWSTR::null();
            if args.TryGetWebMessageAsString(&mut raw).is_ok() {
                let s = take_pwstr(raw);
                if let Ok(val) = serde_json::from_str::<Value>(&s) {
                    // Strictly require exact per-tab CSPRNG token compared in constant time.
                    let token_ok = val
                        .get("__aetherToken")
                        .and_then(|v| v.as_str())
                        .is_some_and(|t| verify_webmessage_token(t, &expected_token));
                    if !token_ok {
                        return Ok(());
                    }
                    if let Some(inline_req) = parse_inline_autofill_request(&val) {
                        let Some(verified_origin) =
                            verify_webmessage_origin(&source_url, &inline_req.origin)
                        else {
                            return Ok(());
                        };
                        let target_window =
                            super::super::accelerators::window_id_for_tab(&tab_id_msg)
                                .unwrap_or(window_id);
                        let _ = proxy.send_event(UserEvent::InlineAutofillRequested {
                            window_id: target_window,
                            tab_id: tab_id_msg.clone(),
                            origin: verified_origin,
                            kind: inline_req.kind,
                        });
                        return Ok(());
                    }
                    if let Some(action) = val.get("__aetherSelection").and_then(|v| v.as_str()) {
                        if !matches!(action, "copy" | "search" | "open" | "translate") {
                            return Ok(());
                        }
                        let text = val
                            .get("text")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim();
                        if !text.is_empty() && text.len() <= MAX_SELECTION_TEXT_LEN {
                            let _ = proxy.send_event(UserEvent::SelectionToolbarAction {
                                tab_id: tab_id_msg.clone(),
                                action: action.to_string(),
                                text: text.to_string(),
                            });
                        }
                    } else if let Some(pass_kind) =
                        val.get("__aetherPassword").and_then(|v| v.as_str())
                    {
                        let claimed_origin = val
                            .get("origin")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim();
                        let Some(origin) = verify_webmessage_origin(&source_url, claimed_origin)
                        else {
                            return Ok(());
                        };
                        match pass_kind {
                            "form-detected" => {
                                let _ = proxy.send_event(UserEvent::PasswordFormDetected {
                                    tab_id: tab_id_msg.clone(),
                                    origin,
                                    focused: false,
                                });
                            }
                            "field-focused" => {
                                let _ = proxy.send_event(UserEvent::PasswordFormDetected {
                                    tab_id: tab_id_msg.clone(),
                                    origin,
                                    focused: true,
                                });
                            }
                            "submitted" => {
                                let title = val
                                    .get("title")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .trim()
                                    .chars()
                                    .take(256)
                                    .collect::<String>();
                                let username = val
                                    .get("username")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .trim()
                                    .chars()
                                    .take(256)
                                    .collect::<String>();
                                let password = val
                                    .get("password")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .chars()
                                    .take(512)
                                    .collect::<String>();
                                if !password.is_empty() {
                                    let _ = proxy.send_event(UserEvent::PasswordFormSubmitted {
                                        tab_id: tab_id_msg.clone(),
                                        origin,
                                        title,
                                        username,
                                        password,
                                    });
                                }
                            }
                            _ => {}
                        }
                    } else if let Some(media_obj) = val.get("__aetherMediaState") {
                        let is_pip = media_obj
                            .get("isPip")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let _ = proxy.send_event(UserEvent::TabMediaStateChanged {
                            tab_id: tab_id_msg.clone(),
                            is_pip,
                        });
                    } else if let Some(scroll_y) =
                        val.get("__aetherScrollY").and_then(|v| v.as_u64())
                    {
                        let clamped = u32::try_from(scroll_y).unwrap_or(u32::MAX);
                        let _ = proxy.send_event(UserEvent::TabScrollYChanged {
                            tab_id: tab_id_msg.clone(),
                            scroll_y: clamped,
                        });
                    } else if let Some(zapper_obj) = val.get("__aetherZapper") {
                        let action = zapper_obj
                            .get("action")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        match action {
                            "selected" => {
                                let selector = zapper_obj
                                    .get("selector")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .trim()
                                    .chars()
                                    .take(512)
                                    .collect::<String>();
                                let stopped = zapper_obj
                                    .get("stopped")
                                    .and_then(|v| v.as_bool())
                                    .unwrap_or(false);
                                if !selector.is_empty() {
                                    let _ = proxy.send_event(UserEvent::ZapperElementSelected {
                                        tab_id: tab_id_msg.clone(),
                                        selector,
                                        stopped,
                                    });
                                }
                            }
                            "stopped" => {
                                let _ = proxy.send_event(UserEvent::ZapperElementSelected {
                                    tab_id: tab_id_msg.clone(),
                                    selector: String::new(),
                                    stopped: true,
                                });
                            }
                            _ => {}
                        }
                    }
                }
            }
            Ok(())
        }));
        let mut token = 0i64;
        let _ = core.add_WebMessageReceived(&msg_handler, &mut token);
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::AsWebViewRef;

    pub fn post_chrome_json<W: AsWebViewRef + ?Sized>(_webview: &W, _json: &str) -> bool {
        false
    }
    pub fn write_text_to_clipboard(_text: &str) -> bool {
        false
    }
    pub fn read_text_from_clipboard() -> Option<String> {
        None
    }
    pub fn clear_clipboard_if_matches(_expected: &str) -> bool {
        false
    }
    pub fn paste_text_in_tab<W: AsWebViewRef + ?Sized>(_webview: &W) {}
    pub fn show_selection_translation<W: AsWebViewRef + ?Sized>(_webview: &W, _translated: &str) {}
    pub fn update_selection_toolbar_locale<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _locale: &crate::app_runtime::LocaleStrings,
    ) {
    }
    pub fn fill_credentials_in_tab<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _username: &str,
        _password: &str,
    ) {
    }
    pub fn fill_credentials_in_tab_if_empty<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _username: &str,
        _password: &str,
    ) {
    }
    pub fn cleanup_tab_bridge_token(_tab_id: &str) {}
    pub fn start_element_zapper<W: AsWebViewRef + ?Sized>(_webview: &W, _tab_id: &str) -> bool {
        false
    }
    pub fn stop_element_zapper<W: AsWebViewRef + ?Sized>(_webview: &W, _tab_id: &str) -> bool {
        false
    }
}

#[cfg(target_os = "windows")]
pub(super) use imp::attach_page_webmessage_bridge;
pub use imp::{
    cleanup_tab_bridge_token, clear_clipboard_if_matches, fill_credentials_in_tab,
    paste_text_in_tab, post_chrome_json, show_selection_translation, start_element_zapper,
    stop_element_zapper, write_text_to_clipboard,
};

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::imp::{
        bounded_utf16_nul_slice, build_combined_page_bridge_js, build_media_and_scroll_monitor_js,
        build_password_manager_js, build_selection_mini_toolbar_js,
    };
    use super::{parse_inline_autofill_request, verify_webmessage_origin, verify_webmessage_token};
    use crate::app_runtime::LocaleStrings;
    use serde_json::json;

    #[test]
    fn bounded_utf16_nul_slice_stops_at_global_size_without_nul_terminator() {
        let non_nul = [b'a' as u16, b'b' as u16, b'c' as u16, b'd' as u16];
        // Simulate GlobalSize returning 6 bytes (3 u16 units) on an un-terminated block
        let bounded = bounded_utf16_nul_slice(&non_nul, 6, 1024);
        assert_eq!(String::from_utf16_lossy(bounded), "abc");

        // Odd byte size truncates cleanly to whole UTF-16 units
        let odd_bounded = bounded_utf16_nul_slice(&non_nul, 5, 1024);
        assert_eq!(String::from_utf16_lossy(odd_bounded), "ab");

        // Zero byte size yields empty slice
        assert!(bounded_utf16_nul_slice(&non_nul, 0, 1024).is_empty());

        // NUL before GlobalSize stops at NUL
        let with_nul = [b'x' as u16, 0, b'y' as u16, b'z' as u16];
        assert_eq!(
            String::from_utf16_lossy(bounded_utf16_nul_slice(&with_nul, 8, 1024)),
            "x"
        );
    }

    #[test]
    fn selection_toolbar_blocks_fullscreen_and_editable_and_supports_toast_translation() {
        let js = build_selection_mini_toolbar_js("tok123", &LocaleStrings::for_language("en"));
        assert!(js.contains("document.fullscreenElement || document.webkitFullscreenElement"));
        assert!(js.contains("fullscreenchange"));
        assert!(js.contains("deepActiveElement"));
        assert!(js.contains("isEditableTarget(sel.anchorNode) || isEditableTarget(sel.focusNode)"));
        assert!(js.contains("window.innerHeight - 52"));
        assert!(js.contains("if (!transBox) {\n      showPill();\n    }"));
    }

    #[test]
    fn media_and_scroll_monitor_tracks_shadow_pip_and_skips_about_blank_scroll() {
        let js = build_media_and_scroll_monitor_js("tok123");
        assert!(js.contains("hasPipActive"));
        assert!(js.contains("el.shadowRoot.pictureInPictureElement"));
        assert!(js.contains("reportPip(false)"));
        assert!(js.contains("p === 'http:' || p === 'https:' || p === 'file:'"));
    }

    #[test]
    fn combined_page_bridge_js_isolates_all_three_scripts_without_dead_guards() {
        let js =
            build_combined_page_bridge_js("tok-combined-999", &LocaleStrings::for_language("en"));
        assert!(!js.contains("let selectionInit = false;"));
        assert!(!js.contains("let passwordMgrInit = false;"));
        assert!(!js.contains("let mediaScrollInit = false;"));
        assert!(js.contains("showSelectionTranslation"));
        assert!(js.contains("selectionLabels"));
        assert!(js.contains("tok-combined-999"));
        assert_eq!(js.matches("  try { (() => {").count(), 3);
        assert_eq!(js.matches("})(); } catch (_) {}").count(), 3);

        // Zero page-visible window.__aether* globals may leak onto window
        for forbidden in [
            "window.__aether",
            "__aetherPasswordMgrInit",
            "__aetherSelectionInit",
            "__aetherSelectionLabels",
            "__aetherShowSelectionTranslation",
            "__aetherMediaScrollInit",
            "Object.defineProperty(window, '__aether",
        ] {
            assert!(
                !js.contains(forbidden),
                "unexpected global leak marker {forbidden} in page bridge JS"
            );
        }
    }

    #[test]
    fn password_autofill_pill_and_webmessage_security_checks() {
        let js = build_password_manager_js("tok-autofill-01");
        assert!(js.contains("attachShadow({ mode: 'closed' })"));
        assert!(js.contains("inline_autofill_request"));
        assert!(js.contains("classifyAutofillKind"));
        assert!(js.contains("hasPasswordInputCandidate"));
        assert!(js.contains("requestAnimationFrame"));
        assert!(js.contains(
            "document.addEventListener('submit', (e) => {\n    if (!e.isTrusted) return;"
        ));
        assert!(js.contains(
            "document.addEventListener('keydown', (e) => {\n    if (!e.isTrusted) return;"
        ));
        assert!(js.contains("'password'"));
        assert!(js.contains("'card'"));
        assert!(js.contains("'address'"));
        assert!(!js.contains("window.__aether"));
        assert!(!js.contains("__aetherAutofill"));

        assert_eq!(
            parse_inline_autofill_request(&json!({
                "type": "inline_autofill_request",
                "origin": "https://shop.example",
                "kind": "card",
            }))
            .map(|r| (r.origin, r.kind)),
            Some(("https://shop.example".to_string(), "card".to_string()))
        );
        assert_eq!(
            parse_inline_autofill_request(&json!({
                "type": "inline_autofill_request",
                "origin": "https://shop.example",
                "kind": "address",
            }))
            .map(|r| (r.origin, r.kind)),
            Some(("https://shop.example".to_string(), "address".to_string()))
        );
        assert!(parse_inline_autofill_request(&json!({
            "type": "inline_autofill_request",
            "origin": "file:///etc/passwd",
            "kind": "password",
        }))
        .is_none());
        assert!(parse_inline_autofill_request(&json!({
            "type": "inline_autofill_request",
            "origin": "https://example.com",
            "kind": "unknown",
        }))
        .is_none());

        // args.Source() origin cross-check blocks spoofed JSON origin claims
        assert_eq!(
            verify_webmessage_origin(
                "https://Shop.Example:443/checkout?item=1",
                "https://shop.example"
            )
            .as_deref(),
            Some("https://shop.example")
        );
        assert!(
            verify_webmessage_origin("https://evil.example/phish", "https://bank.example")
                .is_none()
        );
        assert!(verify_webmessage_origin("file:///C:/evil.html", "https://bank.example").is_none());
        assert!(verify_webmessage_origin(
            "aether-chrome://localhost/index.html",
            "aether-chrome://localhost"
        )
        .is_none());

        // Constant-time token comparison
        assert!(verify_webmessage_token(
            "secret-token-123",
            "secret-token-123"
        ));
        assert!(!verify_webmessage_token(
            "secret-token-124",
            "secret-token-123"
        ));
        assert!(!verify_webmessage_token("", ""));
    }

    #[test]
    fn element_zapper_overlay_uses_closed_shadow_dom_symbol_and_zero_globals() {
        let js = super::imp::build_element_zapper_js("tok-zapper-123");
        assert!(js.contains("attachShadow({ mode: 'closed' })"));
        assert!(js.contains("Symbol('aetherZapperHost')"));
        assert!(js.contains("__aetherZapper"));
        assert!(js.contains("tok-zapper-123"));
        assert!(!js.contains("window.__aether"));
        let stop_js = super::imp::build_stop_element_zapper_js("tok-zapper-123");
        assert!(stop_js.contains("aether-zapper-stop-"));
        assert!(stop_js.contains("tok-zapper-123"));
    }
}
