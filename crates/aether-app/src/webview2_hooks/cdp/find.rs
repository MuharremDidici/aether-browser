//! Non-destructive find-in-page helper backed by the CSS Custom Highlight API.
//!
//! # Security Trust Boundary (WebView2 Main-World `ExecuteScript`)
//! WebView2 `ExecuteScript` runs in the page's main JavaScript world rather than an isolated
//! extension world. Storing find state under a non-enumerable per-tab ephemeral CSPRNG key
//! (rotated on `stop_find` and evicted on tab close) avoids `window.__aether*` collisions and
//! cross-tab/cross-origin correlation, while all returned match counts are validated as bounded
//! integers in Rust and no privileged capabilities are exposed to page JS.

#[cfg(any(target_os = "windows", test))]
const MAX_FIND_KEY_ENTRIES: usize = 128;

#[cfg(any(target_os = "windows", test))]
fn fresh_find_store_key() -> String {
    let tok = aether_vault::generate_hex_token_256();
    format!("_{}", *tok)
}

#[cfg(any(target_os = "windows", test))]
fn tab_find_keys() -> &'static std::sync::Mutex<std::collections::HashMap<usize, (String, String)>>
{
    use std::sync::{LazyLock, Mutex};
    static TAB_FIND_KEYS: LazyLock<Mutex<std::collections::HashMap<usize, (String, String)>>> =
        LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));
    &TAB_FIND_KEYS
}

#[cfg(any(target_os = "windows", test))]
fn get_or_create_find_store_key(core_key: usize, tab_id: &str) -> String {
    if let Ok(mut map) = tab_find_keys().lock() {
        if let Some((stored_tab, key)) = map.get(&core_key) {
            if stored_tab == tab_id {
                return key.clone();
            }
        }
        if map.len() >= MAX_FIND_KEY_ENTRIES && !map.contains_key(&core_key) {
            if let Some(evict_k) = map.keys().next().copied() {
                map.remove(&evict_k);
            }
        }
        let key = fresh_find_store_key();
        map.insert(core_key, (tab_id.to_string(), key.clone()));
        return key;
    }
    fresh_find_store_key()
}

#[cfg(target_os = "windows")]
fn take_find_store_key(core_key: usize) -> Option<String> {
    tab_find_keys()
        .lock()
        .ok()
        .and_then(|mut map| map.remove(&core_key).map(|(_, key)| key))
}

#[cfg(target_os = "windows")]
pub(crate) fn cleanup_find_store_key(tab_id: &str) {
    if let Ok(mut map) = tab_find_keys().lock() {
        map.retain(|_, (stored_tab, _)| stored_tab != tab_id);
    }
}

#[cfg(any(target_os = "windows", test))]
fn encode_find_store_key_json(store_key: &str) -> String {
    serde_json::to_string(store_key).unwrap_or_else(|_| "\"\"".into())
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn build_stop_find_script_with_key(store_key: &str) -> String {
    let store_key_json = encode_find_store_key_json(store_key);
    format!(
        r#"(() => {{
  const FIND_KEY = {store_key_json};
  const clearWin = (w) => {{
    try {{
      if (w.CSS && w.CSS.highlights) {{
        w.CSS.highlights.delete('aether-find');
        w.CSS.highlights.delete('aether-find-active');
      }}
      w.getSelection()?.removeAllRanges();
    }} catch (_) {{}}
  }};
  const st = window[FIND_KEY];
  clearWin(window);
  if (st && Array.isArray(st.wins)) {{
    for (const w of st.wins) {{ if (w) clearWin(w); }}
  }}
  try {{ delete window[FIND_KEY]; }} catch (_) {{}}
}})();"#
    )
}

#[cfg(test)]
pub(crate) fn build_stop_find_script() -> String {
    build_stop_find_script_with_key(&fresh_find_store_key())
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn build_find_in_page_script_with_key(
    store_key: &str,
    query: &str,
    forward: bool,
    match_case: bool,
    find_next: bool,
) -> String {
    let q_json = serde_json::to_string(query).unwrap_or_else(|_| "\"\"".into());
    let store_key_json = encode_find_store_key_json(store_key);
    // Non-destructive CSS Custom Highlight API + Unicode-safe UTF-16 offset mapping
    // (avoids mutating React/Vue DOM with <mark> elements, handles Turkish İ -> i\u0307 expansion,
    // and traverses open shadowRoot + accessible same-origin iframe.contentDocument trees up to 5,000 matches).
    // State is kept under a non-enumerable per-session CSPRNG key (never `window.__aetherFind`).
    format!(
        r#"(() => {{
  const FIND_KEY = {store_key_json};
  const query = {q_json};
  const forward = {forward};
  const matchCase = {match_case};
  const findNext = {find_next};
  const MAX_MATCHES = 5000;
  const clearHighlights = (prevState) => {{
    try {{
      const wins = new Set([window]);
      if (prevState && Array.isArray(prevState.wins)) {{
        for (const w of prevState.wins) {{ if (w) wins.add(w); }}
      }}
      for (const w of wins) {{
        try {{
          if (w.CSS && w.CSS.highlights) {{
            w.CSS.highlights.delete('aether-find');
            w.CSS.highlights.delete('aether-find-active');
          }}
          w.getSelection?.()?.removeAllRanges();
        }} catch (_) {{}}
      }}
    }} catch (_) {{}}
  }};
  const ensureHighlightStyle = (styleParent) => {{
    try {{
      if (!styleParent) return;
      const existing = styleParent.getElementById
        ? styleParent.getElementById('aether-find-style')
        : styleParent.querySelector('#aether-find-style');
      if (existing) return;
      const style = (styleParent.ownerDocument || styleParent).createElement('style');
      style.id = 'aether-find-style';
      style.textContent = '::highlight(aether-find){{background:#f59e0b;color:#000;}}::highlight(aether-find-active){{background:#6366f1;color:#fff;}}';
      const target = styleParent.nodeType === 9 ? (styleParent.head || styleParent.documentElement) : styleParent;
      if (target) target.appendChild(style);
    }} catch (_) {{}}
  }};
  const foldedWithMap = (str) => {{
    if (matchCase) return {{ folded: str, map: null }};
    let folded = '';
    const map = [];
    for (let i = 0; i < str.length; ) {{
      const cp = str.codePointAt(i);
      const ch = String.fromCodePoint(cp);
      const unitLen = cp > 0xFFFF ? 2 : 1;
      const low = ch.toLocaleLowerCase();
      for (let j = 0; j < low.length; j++) map.push([i, i + unitLen]);
      folded += low;
      i += unitLen;
    }}
    map.push([str.length, str.length]);
    return {{ folded, map }};
  }};
  const prev = window[FIND_KEY];
  if (!query) {{ clearHighlights(prev); try {{ delete window[FIND_KEY]; }} catch (_) {{}} return {{ activeMatchOrdinal: 0, matches: 0 }}; }}
  if (!findNext || !prev || prev.query !== query || prev.matchCase !== matchCase) {{
    clearHighlights(prev);
    const needle = matchCase ? query : query.toLocaleLowerCase();
    const ranges = [];
    const matchedWins = new Set([window]);
    const matchedStyleRoots = new Set();
    if (needle.length > 0) {{
      const visitedDocs = new WeakSet();
      const collectFromRoot = (root, ownerDoc, styleRoot) => {{
        if (!root || ranges.length >= MAX_MATCHES) return;
        const doc = ownerDoc || (root.nodeType === 9 ? root : root.ownerDocument) || document;
        let walkRoot = root;
        if (root.nodeType === 9) {{
          if (visitedDocs.has(root)) return;
          visitedDocs.add(root);
          walkRoot = root.body || root.documentElement;
          if (!walkRoot) return;
        }}
        const walker = doc.createTreeWalker(
          walkRoot,
          NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT,
          (node) => {{
            if (node.nodeType === 1 && /^(SCRIPT|STYLE|NOSCRIPT|TEXTAREA|INPUT)$/i.test(node.tagName)) {{
              return NodeFilter.FILTER_REJECT;
            }}
            return NodeFilter.FILTER_ACCEPT;
          }}
        );
        let n;
        while ((n = walker.nextNode()) && ranges.length < MAX_MATCHES) {{
          if (n.nodeType === 1) {{
            if (n.shadowRoot) {{
              collectFromRoot(n.shadowRoot, doc, n.shadowRoot);
            }}
            if (n.tagName === 'IFRAME' || n.tagName === 'FRAME') {{
              try {{
                const childDoc = n.contentDocument;
                if (childDoc && (childDoc.body || childDoc.documentElement)) {{
                  collectFromRoot(childDoc, childDoc, childDoc);
                }}
              }} catch (_) {{}}
            }}
            continue;
          }}
          if (n.nodeType !== 3) continue;
          const parentEl = n.parentElement;
          if (parentEl && /^(SCRIPT|STYLE|NOSCRIPT|TEXTAREA|INPUT)$/i.test(parentEl.tagName)) continue;
          if (!parentEl && !(n.parentNode && n.parentNode.nodeType === 11)) continue;
          const text = n.nodeValue || '';
          if (!text) continue;
          const {{ folded, map }} = foldedWithMap(text);
          let idx = 0, pos;
          while ((pos = folded.indexOf(needle, idx)) !== -1 && ranges.length < MAX_MATCHES) {{
            const startOrig = map ? map[pos][0] : pos;
            const endFold = pos + needle.length - 1;
            const endOrig = map ? map[Math.min(endFold, map.length - 2)][1] : (pos + needle.length);
            const range = doc.createRange();
            range.setStart(n, startOrig);
            range.setEnd(n, endOrig);
            ranges.push(range);
            if (doc.defaultView) matchedWins.add(doc.defaultView);
            matchedStyleRoots.add(styleRoot || doc);
            idx = pos + needle.length;
          }}
        }}
      }};
      collectFromRoot(document, document, document);
    }}
    Object.defineProperty(window, FIND_KEY, {{
      value: {{
        query,
        matchCase,
        ranges,
        index: ranges.length > 0 ? 0 : -1,
        wins: Array.from(matchedWins),
        styleRoots: Array.from(matchedStyleRoots),
      }},
      enumerable: false,
      writable: false,
      configurable: true,
    }});
  }} else if (prev.ranges.length > 0) {{
    prev.index = forward
      ? (prev.index + 1) % prev.ranges.length
      : (prev.index - 1 + prev.ranges.length) % prev.ranges.length;
  }}
  const st = window[FIND_KEY];
  if (st && st.ranges.length > 0 && st.index >= 0) {{
    const activeRange = st.ranges[st.index];
    const activeDoc = activeRange.startContainer?.ownerDocument || document;
    const activeWin = activeDoc.defaultView || window;
    try {{
      if (window.CSS && CSS.highlights && typeof Highlight !== 'undefined') {{
        for (const sr of (st.styleRoots || [document])) ensureHighlightStyle(sr);
        const byWin = new Map();
        for (const w of (st.wins || [window])) byWin.set(w, []);
        for (let i = 0; i < st.ranges.length; i++) {{
          if (i === st.index) continue;
          const r = st.ranges[i];
          const w = r.startContainer?.ownerDocument?.defaultView || window;
          if (!byWin.has(w)) byWin.set(w, []);
          byWin.get(w).push(r);
        }}
        for (const [w, inactiveList] of byWin.entries()) {{
          try {{
            if (!w.CSS || !w.CSS.highlights || typeof w.Highlight === 'undefined') continue;
            if (inactiveList.length > 0) w.CSS.highlights.set('aether-find', new w.Highlight(...inactiveList));
            else w.CSS.highlights.delete('aether-find');
            if (w !== activeWin) w.CSS.highlights.delete('aether-find-active');
          }} catch (_) {{}}
        }}
        if (activeWin.CSS && activeWin.CSS.highlights && typeof activeWin.Highlight !== 'undefined') {{
          activeWin.CSS.highlights.set('aether-find-active', new activeWin.Highlight(activeRange));
        }}
      }} else {{
        const sel = activeWin.getSelection();
        if (sel) {{ sel.removeAllRanges(); sel.addRange(activeRange); }}
      }}
    }} catch (_) {{}}
    const scrollTarget = activeRange.startContainer?.parentElement || activeRange.startContainer?.parentNode?.host;
    if (scrollTarget && scrollTarget.scrollIntoView) {{
      scrollTarget.scrollIntoView({{ behavior: 'smooth', block: 'center', inline: 'nearest' }});
    }}
    return {{ activeMatchOrdinal: st.index + 1, matches: st.ranges.length }};
  }}
  return {{ activeMatchOrdinal: 0, matches: 0 }};
}})()"#
    )
}

#[cfg(test)]
pub(crate) fn build_find_in_page_script(
    query: &str,
    forward: bool,
    match_case: bool,
    find_next: bool,
) -> String {
    build_find_in_page_script_with_key(
        &fresh_find_store_key(),
        query,
        forward,
        match_case,
        find_next,
    )
}

#[cfg(target_os = "windows")]
mod win {
    use super::super::super::AsWebViewRef;
    use super::{
        build_find_in_page_script_with_key, build_stop_find_script_with_key,
        get_or_create_find_store_key, take_find_store_key,
    };
    use crate::events::UserEvent;
    use serde_json::Value;
    use tao::event_loop::EventLoopProxy;
    use webview2_com::ExecuteScriptCompletedHandler;
    use windows::core::{Interface, HSTRING};

    pub fn find_in_page<W: AsWebViewRef + ?Sized>(
        webview: &W,
        tab_id: String,
        query: &str,
        forward: bool,
        match_case: bool,
        find_next: bool,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        // SAFETY: Runs find-in-page script on a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            if let Some(core) = webview.wv_core() {
                let core_key = core.as_raw() as usize;
                let store_key = get_or_create_find_store_key(core_key, &tab_id);
                let script = build_find_in_page_script_with_key(
                    &store_key, query, forward, match_case, find_next,
                );
                let script_h = HSTRING::from(script);
                let handler = ExecuteScriptCompletedHandler::create(Box::new(move |_hr, raw| {
                    let parsed: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                    let active = parsed
                        .get("activeMatchOrdinal")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
                    let matches =
                        parsed.get("matches").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    let _ = proxy.send_event(UserEvent::FindInPageResult {
                        tab_id: tab_id.clone(),
                        active_match_ordinal: active,
                        matches,
                    });
                    Ok(())
                }));
                let _ = core.ExecuteScript(&script_h, &handler);
            }
        }
    }

    pub fn stop_find<W: AsWebViewRef + ?Sized>(webview: &W) {
        let Some(core) = webview.wv_core() else {
            return;
        };
        let core_key = core.as_raw() as usize;
        let Some(store_key) = take_find_store_key(core_key) else {
            return;
        };
        let script = build_stop_find_script_with_key(&store_key);
        let _ = webview.wv_eval(&script);
    }
}

#[cfg(target_os = "windows")]
pub use win::{find_in_page, stop_find};
