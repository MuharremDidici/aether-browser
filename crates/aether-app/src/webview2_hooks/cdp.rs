//! Chrome DevTools Protocol (CDP), page extraction, capture, print-to-PDF, and find-in-page hooks.

use super::{escape_html, AsWebViewRef};
use crate::events::UserEvent;
use aether_core::models::ScreenshotClip;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tao::event_loop::EventLoopProxy;

/// Extracts `(width, height)` from a PNG IHDR chunk (bytes 16..24).
pub fn parse_png_dimensions(png_bytes: &[u8]) -> Option<(u32, u32)> {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if png_bytes.len() < 24 || &png_bytes[..8] != PNG_SIG || &png_bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([png_bytes[16], png_bytes[17], png_bytes[18], png_bytes[19]]);
    let height = u32::from_be_bytes([png_bytes[20], png_bytes[21], png_bytes[22], png_bytes[23]]);
    Some((width, height))
}

/// Builds JSON parameters for CDP `Page.captureScreenshot`.
pub fn build_cdp_capture_screenshot_params(
    clip: Option<ScreenshotClip>,
    capture_beyond_viewport: bool,
) -> String {
    match clip {
        Some(c) => json!({
            "format": "png",
            "clip": {
                "x": c.x,
                "y": c.y,
                "width": c.width.max(1),
                "height": c.height.max(1),
                "scale": 1
            }
        })
        .to_string(),
        None => json!({
            "format": "png",
            "captureBeyondViewport": capture_beyond_viewport
        })
        .to_string(),
    }
}

/// Builds JSON parameters for CDP `Storage.clearDataForOrigin` (forgetful browsing).
pub fn build_clear_origin_storage_cdp_params(origin: &str) -> Option<String> {
    let trimmed = origin.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return None;
    }
    let canonical = parsed.origin().ascii_serialization();
    Some(
        json!({
            "origin": canonical,
            "storageTypes": "cookies,local_storage,indexeddb,cache_storage,service_workers"
        })
        .to_string(),
    )
}

pub(crate) fn build_find_in_page_script(
    query: &str,
    forward: bool,
    match_case: bool,
    find_next: bool,
) -> String {
    let q_json = serde_json::to_string(query).unwrap_or_else(|_| "\"\"".into());
    // Non-destructive CSS Custom Highlight API + Unicode-safe UTF-16 offset mapping
    // (avoids mutating React/Vue DOM with <mark> elements, handles Turkish İ -> i\u0307 expansion,
    // and traverses open shadowRoot + accessible same-origin iframe.contentDocument trees up to 5,000 matches).
    format!(
        r#"(() => {{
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
  const prev = window.__aetherFind;
  if (!query) {{ clearHighlights(prev); window.__aetherFind = null; return {{ activeMatchOrdinal: 0, matches: 0 }}; }}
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
    window.__aetherFind = {{
      query,
      matchCase,
      ranges,
      index: ranges.length > 0 ? 0 : -1,
      wins: Array.from(matchedWins),
      styleRoots: Array.from(matchedStyleRoots),
    }};
  }} else if (prev.ranges.length > 0) {{
    prev.index = forward
      ? (prev.index + 1) % prev.ranges.length
      : (prev.index - 1 + prev.ranges.length) % prev.ranges.length;
  }}
  const st = window.__aetherFind;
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

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use base64::Engine;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_7, COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
    };
    use webview2_com::{
        CallDevToolsProtocolMethodCompletedHandler, CapturePreviewCompletedHandler,
        ExecuteScriptCompletedHandler, PrintToPdfCompletedHandler,
    };
    use windows::core::{w, Interface, HSTRING};
    use windows::Win32::System::Com::StructuredStorage::{
        CreateStreamOnHGlobal, GetHGlobalFromStream,
    };
    use windows::Win32::System::Com::{IStream, STATFLAG_NONAME, STATSTG};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    /// Reads the exact byte payload from an `IStream` using `IStream::Stat().cbSize`
    /// (prevents trailing uninitialized `GlobalSize` padding bytes in PNG/JPEG captures).
    fn read_exact_istream_bytes(stream: &IStream) -> Vec<u8> {
        // SAFETY: `stream` is a live HGLOBAL-backed COM `IStream` returned by WebView2 `CapturePreview`.
        unsafe {
            let mut stat = STATSTG::default();
            let exact_len = if stream.Stat(&mut stat, STATFLAG_NONAME).is_ok() {
                stat.cbSize as usize
            } else {
                0
            };
            let mut bytes = Vec::new();
            if let Ok(hglobal) = GetHGlobalFromStream(stream) {
                let alloc_size = GlobalSize(hglobal);
                let copy_len = if exact_len > 0 {
                    exact_len.min(alloc_size)
                } else {
                    alloc_size
                };
                if copy_len > 0 {
                    let ptr = GlobalLock(hglobal) as *const u8;
                    if !ptr.is_null() {
                        bytes.extend_from_slice(std::slice::from_raw_parts(ptr, copy_len));
                        let _ = GlobalUnlock(hglobal);
                    }
                }
            }
            bytes
        }
    }

    /// Triggers V8/Blink garbage collection on a WebView2 instance via CDP `HeapProfiler.collectGarbage`.
    pub fn collect_garbage_cdp<W: AsWebViewRef + ?Sized>(webview: &W) -> bool {
        // SAFETY: Invokes a CDP method on `webview`'s live `ICoreWebView2` on the UI STA thread.
        unsafe {
            let Some(core) = webview.wv_core() else {
                return false;
            };
            core.CallDevToolsProtocolMethod(w!("HeapProfiler.collectGarbage"), w!("{}"), None)
                .is_ok()
        }
    }

    /// Applies real Opera GX+ per-tab network throttling via Chrome DevTools Protocol
    /// (`Network.enable` + `Network.emulateNetworkConditions`, and `Network.disable` when off).
    pub fn apply_network_throttle_cdp<W: AsWebViewRef + ?Sized>(
        webview: &W,
        enabled: bool,
        download_kbps: u64,
        upload_kbps: u64,
    ) -> bool {
        // SAFETY: Invokes CDP `Network.*` methods on `webview`'s live `ICoreWebView2` on the UI STA thread.
        unsafe {
            let Some(core) = webview.wv_core() else {
                return false;
            };
            if !enabled {
                let reset = json!({
                    "offline": false,
                    "latency": 0,
                    "downloadThroughput": -1,
                    "uploadThroughput": -1
                })
                .to_string();
                let _ = core.CallDevToolsProtocolMethod(
                    w!("Network.emulateNetworkConditions"),
                    &HSTRING::from(reset),
                    None,
                );
                return core
                    .CallDevToolsProtocolMethod(w!("Network.disable"), w!("{}"), None)
                    .is_ok();
            }
            let _ = core.CallDevToolsProtocolMethod(w!("Network.enable"), w!("{}"), None);
            let dl_bps: i64 = if download_kbps > 0 {
                (download_kbps.saturating_mul(1024)) as i64
            } else {
                -1
            };
            let ul_bps: i64 = if upload_kbps > 0 {
                (upload_kbps.saturating_mul(1024)) as i64
            } else {
                -1
            };
            let params = json!({
                "offline": false,
                "latency": 0,
                "downloadThroughput": dl_bps,
                "uploadThroughput": ul_bps
            })
            .to_string();
            let params_h = HSTRING::from(params);
            core.CallDevToolsProtocolMethod(w!("Network.emulateNetworkConditions"), &params_h, None)
                .is_ok()
        }
    }

    /// Clears origin storage (`cookies,local_storage,indexeddb,cache_storage,service_workers`)
    /// via CDP `Storage.clearDataForOrigin`, invoking `on_done(ok)` when CDP completes.
    pub fn clear_origin_storage_cdp_with_done<W: AsWebViewRef + ?Sized, F>(
        webview: &W,
        origin: &str,
        on_done: F,
    ) -> bool
    where
        F: FnOnce(bool) + Send + 'static,
    {
        let cb_slot = Arc::new(Mutex::new(Some(on_done)));
        let Some(params) = build_clear_origin_storage_cdp_params(origin) else {
            if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                cb(false);
            }
            return false;
        };
        // SAFETY: Invokes CDP `Storage.clearDataForOrigin` on a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            let Some(core) = webview.wv_core() else {
                if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                    cb(false);
                }
                return false;
            };
            let params_h = HSTRING::from(params);
            let cb_done = cb_slot.clone();
            let handler =
                CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, _raw| {
                    if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                        cb(hr.is_ok());
                    }
                    Ok(())
                }));
            if core
                .CallDevToolsProtocolMethod(w!("Storage.clearDataForOrigin"), &params_h, &handler)
                .is_err()
            {
                if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                    cb(false);
                }
                return false;
            }
            true
        }
    }

    /// Clears origin storage (`cookies,local_storage,indexeddb,cache_storage,service_workers`)
    /// via CDP `Storage.clearDataForOrigin` for Forgetful Browsing.
    #[allow(dead_code)]
    pub fn clear_origin_storage_cdp<W: AsWebViewRef + ?Sized>(webview: &W, origin: &str) -> bool {
        clear_origin_storage_cdp_with_done(webview, origin, |_| {})
    }

    /// Captures a PNG screenshot via CDP `Page.captureScreenshot` with optional `clip` or
    /// `captureBeyondViewport`, delivering decoded PNG bytes to `callback`.
    fn capture_screenshot_cdp<W: AsWebViewRef + ?Sized, F>(
        webview: &W,
        clip: Option<ScreenshotClip>,
        capture_beyond_viewport: bool,
        callback: F,
    ) where
        F: FnOnce(Option<Vec<u8>>) + Send + 'static,
    {
        let cb_slot = Arc::new(Mutex::new(Some(callback)));
        // SAFETY: Invokes CDP `Page.captureScreenshot` on a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            let Some(core) = webview.wv_core() else {
                if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                    cb(None);
                }
                return;
            };
            let cb_done = cb_slot.clone();
            let handler =
                CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, raw| {
                    let bytes = if hr.is_ok() {
                        serde_json::from_str::<Value>(&raw)
                            .ok()
                            .and_then(|v| v.get("data").and_then(|d| d.as_str()).map(String::from))
                            .and_then(|b64| {
                                base64::engine::general_purpose::STANDARD.decode(b64).ok()
                            })
                    } else {
                        None
                    };
                    if let Some(cb) = cb_done.lock().ok().and_then(|mut g| g.take()) {
                        cb(bytes);
                    }
                    Ok(())
                }));
            let params_str = build_cdp_capture_screenshot_params(clip, capture_beyond_viewport);
            let params_h = HSTRING::from(params_str);
            if core
                .CallDevToolsProtocolMethod(w!("Page.captureScreenshot"), &params_h, &handler)
                .is_err()
            {
                if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                    cb(None);
                }
            }
        }
    }

    /// Captures a full-page PNG screenshot via CDP `Page.captureScreenshot` (`captureBeyondViewport: true`)
    /// and delivers the decoded PNG bytes to `callback`.
    pub fn capture_fullpage_screenshot_cdp<W: AsWebViewRef + ?Sized, F>(webview: &W, callback: F)
    where
        F: FnOnce(Option<Vec<u8>>) + Send + 'static,
    {
        capture_screenshot_cdp(webview, None, true, callback);
    }

    /// Captures a clipped region PNG screenshot via CDP `Page.captureScreenshot`, offsetting
    /// viewport-relative `clip` coordinates by `(window.scrollX, window.scrollY)`.
    pub fn capture_region_screenshot_cdp<W: AsWebViewRef + ?Sized, F>(
        webview: &W,
        clip: ScreenshotClip,
        callback: F,
    ) where
        F: FnOnce(Option<Vec<u8>>) + Send + 'static,
    {
        let cb_slot = Arc::new(Mutex::new(Some(callback)));
        // SAFETY: Executes scroll-offset script and CDP `Page.captureScreenshot` on a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            let Some(core) = webview.wv_core() else {
                if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                    cb(None);
                }
                return;
            };
            let core_for_cdp = core.clone();
            let cb_scroll = cb_slot.clone();
            let scroll_handler =
                ExecuteScriptCompletedHandler::create(Box::new(move |_hr, raw| {
                    let val: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                    let sx = val.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0).round() as i32;
                    let sy = val.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0).round() as i32;
                    let page_clip = ScreenshotClip {
                        x: (clip.x as i64 + sx as i64).max(0) as u32,
                        y: (clip.y as i64 + sy as i64).max(0) as u32,
                        width: clip.width,
                        height: clip.height,
                    };
                    let params_str = build_cdp_capture_screenshot_params(Some(page_clip), false);
                    let params_h = HSTRING::from(params_str);
                    let cb_cdp = cb_scroll.clone();
                    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
                        move |hr, raw| {
                            let bytes = if hr.is_ok() {
                                serde_json::from_str::<Value>(&raw)
                                    .ok()
                                    .and_then(|v| {
                                        v.get("data").and_then(|d| d.as_str()).map(String::from)
                                    })
                                    .and_then(|b64| {
                                        base64::engine::general_purpose::STANDARD.decode(b64).ok()
                                    })
                            } else {
                                None
                            };
                            if let Some(cb) = cb_cdp.lock().ok().and_then(|mut g| g.take()) {
                                cb(bytes);
                            }
                            Ok(())
                        },
                    ));
                    if core_for_cdp
                        .CallDevToolsProtocolMethod(
                            w!("Page.captureScreenshot"),
                            &params_h,
                            &handler,
                        )
                        .is_err()
                    {
                        if let Some(cb) = cb_scroll.lock().ok().and_then(|mut g| g.take()) {
                            cb(None);
                        }
                    }
                    Ok(())
                }));
            if core
                .ExecuteScript(
                    w!("({ x: window.scrollX || window.pageXOffset || 0, y: window.scrollY || window.pageYOffset || 0 })"),
                    &scroll_handler,
                )
                .is_err()
            {
                if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                    cb(None);
                }
            }
        }
    }

    pub fn extract_translatable_nodes_async<W: AsWebViewRef + ?Sized>(
        webview: &W,
        tab_id: String,
        target_lang: String,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let is_ai_extract = ipc_id.starts_with("__aether_ai__:");
        let script = if is_ai_extract {
            r#"(() => {
  const SKIP = new Set(['SCRIPT','STYLE','NOSCRIPT','CODE','PRE','TEXTAREA','INPUT','SVG','MATH','KBD']);
  const texts = [];
  const walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT);
  let n;
  while ((n = walker.nextNode()) && texts.length < 400) {
    const parent = n.parentElement;
    if (!parent || SKIP.has(parent.tagName) || parent.isContentEditable) continue;
    if (parent.closest && parent.closest('script,style,code,pre,textarea,input,svg,[contenteditable=""],[contenteditable="true"],[contenteditable="plaintext-only"]')) continue;
    const trimmed = (n.nodeValue || '').trim();
    if (trimmed.length < 2 || /^[\d\s\p{P}\p{S}]+$/u.test(trimmed)) continue;
    texts.push(trimmed);
  }
  window.__aetherAiExtract = texts;
  return texts;
})()"#
        } else {
            r#"(() => {
  const SKIP = new Set(['SCRIPT','STYLE','NOSCRIPT','CODE','PRE','TEXTAREA','INPUT','SVG','MATH','KBD']);
  if (!window.__aetherOrigText) window.__aetherOrigText = new WeakMap();
  const nodes = [];
  const texts = [];
  const walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT);
  let n;
  while ((n = walker.nextNode()) && nodes.length < 400) {
    const parent = n.parentElement;
    if (!parent || SKIP.has(parent.tagName) || parent.isContentEditable) continue;
    if (parent.closest && parent.closest('script,style,code,pre,textarea,input,svg,[contenteditable=""],[contenteditable="true"],[contenteditable="plaintext-only"]')) continue;
    const orig = window.__aetherOrigText.has(n) ? window.__aetherOrigText.get(n) : (n.nodeValue || '');
    const trimmed = orig.trim();
    if (trimmed.length < 2 || /^[\d\s\p{P}\p{S}]+$/u.test(trimmed)) continue;
    if (!window.__aetherOrigText.has(n)) window.__aetherOrigText.set(n, orig);
    nodes.push(n);
    texts.push(trimmed);
  }
  window.__aetherTransNodes = nodes;
  return texts;
})()"#
        };

        // SAFETY: Executes DOM text-extraction script on a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            let Some(core) = webview.wv_core() else {
                let _ = proxy.send_event(UserEvent::TranslateDomExtractFailed { tab_id, ipc_id });
                return;
            };
            let script_h = HSTRING::from(script);
            let err_tab_id = tab_id.clone();
            let err_ipc_id = ipc_id.clone();
            let err_proxy = proxy.clone();
            let handler = ExecuteScriptCompletedHandler::create(Box::new(move |hr, raw| {
                if hr.is_err() {
                    let _ =
                        proxy.send_event(UserEvent::TranslateDomExtractFailed { tab_id, ipc_id });
                    return Ok(());
                }
                let texts: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
                let _ = proxy.send_event(UserEvent::TranslateDomExtracted {
                    tab_id,
                    target_lang: target_lang.clone(),
                    ipc_id,
                    texts,
                });
                Ok(())
            }));
            if core.ExecuteScript(&script_h, &handler).is_err() {
                let _ = err_proxy.send_event(UserEvent::TranslateDomExtractFailed {
                    tab_id: err_tab_id,
                    ipc_id: err_ipc_id,
                });
            }
        }
    }

    pub fn apply_translated_nodes<W: AsWebViewRef + ?Sized>(webview: &W, translations: &[String]) {
        let arr_json = serde_json::to_string(translations).unwrap_or_else(|_| "[]".into());
        let script = format!(
            r#"(() => {{
  const nodes = window.__aetherTransNodes || [];
  const translated = {arr_json};
  for (let i = 0; i < Math.min(nodes.length, translated.length); i++) {{
    const n = nodes[i];
    const orig = (window.__aetherOrigText && window.__aetherOrigText.get(n)) || n.nodeValue || '';
    const lead = orig.match(/^\s*/)?.[0] || '';
    const trail = orig.match(/\s*$/)?.[0] || '';
    if (translated[i]) n.nodeValue = lead + translated[i] + trail;
  }}
}})()"#
        );
        let _ = webview.wv_eval(&script);
    }

    pub fn restore_translated_nodes<W: AsWebViewRef + ?Sized>(webview: &W) {
        let _ = webview.wv_eval(
            r#"(() => {
  const nodes = window.__aetherTransNodes || [];
  const origMap = window.__aetherOrigText;
  if (!origMap) return;
  for (const n of nodes) {
    if (origMap.has(n)) n.nodeValue = origMap.get(n);
  }
})()"#,
        );
    }

    pub fn print_to_pdf_with_done<W: AsWebViewRef + ?Sized, F>(
        webview: &W,
        download_dir: PathBuf,
        on_done: F,
    ) where
        F: FnOnce(Result<PathBuf, String>) + Send + 'static,
    {
        let slot: std::sync::Arc<std::sync::Mutex<Option<F>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Some(on_done)));
        let finish = |slot: &std::sync::Arc<std::sync::Mutex<Option<F>>>,
                      res: Result<PathBuf, String>| {
            if let Some(cb) = slot.lock().ok().and_then(|mut g| g.take()) {
                cb(res);
            }
        };

        // SAFETY: Invokes `ICoreWebView2_7::PrintToPdf` on a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            let Some(core) = webview.wv_core() else {
                finish(&slot, Err("WebView2 CoreWebView2 unavailable".to_string()));
                return;
            };
            let Ok(core7) = core.cast::<ICoreWebView2_7>() else {
                finish(
                    &slot,
                    Err("WebView2 ICoreWebView2_7 unavailable".to_string()),
                );
                return;
            };
            if let Err(e) = std::fs::create_dir_all(&download_dir) {
                finish(
                    &slot,
                    Err(format!("Failed to create PDF output directory: {e}")),
                );
                return;
            }
            let pdf_path = download_dir.join(format!(
                "aether-page-{}.pdf",
                aether_core::models::now_millis()
            ));
            let path_str = pdf_path.to_string_lossy().to_string();
            let path_h = HSTRING::from(&path_str);
            let cb_slot = std::sync::Arc::clone(&slot);
            let handler = PrintToPdfCompletedHandler::create(Box::new(move |hr, ok| {
                let res = if hr.is_ok() && ok {
                    Ok(pdf_path.clone())
                } else {
                    Err(format!("PrintToPdf failed (hr={hr:?}, ok={ok})"))
                };
                if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                    cb(res);
                }
                Ok(())
            }));
            if let Err(e) = core7.PrintToPdf(&path_h, None, &handler) {
                finish(&slot, Err(format!("PrintToPdf COM call failed: {e}")));
            }
        }
    }

    pub fn print_to_pdf_async<W: AsWebViewRef + ?Sized>(
        webview: &W,
        download_dir: PathBuf,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        print_to_pdf_with_done(webview, download_dir, move |res| {
            if ipc_id.is_empty() {
                if let Ok(path) = res {
                    std::thread::spawn(move || {
                        let filename = path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "aether-page.pdf".into());
                        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                        let sha = super::super::downloads::compute_file_sha256(&path);
                        let now = aether_core::models::now_millis();
                        let item = aether_core::models::DownloadItem {
                            id: uuid::Uuid::new_v4().to_string(),
                            filename,
                            url: "about:print-to-pdf".into(),
                            save_path: path.to_string_lossy().to_string(),
                            mime_type: "application/pdf".into(),
                            total_bytes: size,
                            received_bytes: size,
                            speed_bytes_per_sec: 0,
                            state: "completed".into(),
                            started_at: now,
                            completed_at: Some(now),
                            sha256: sha,
                            is_dangerous: false,
                            danger_reason: None,
                        };
                        let _ = proxy.send_event(UserEvent::DownloadUpdated {
                            item,
                            tab_id: String::new(),
                            is_private: false,
                        });
                    });
                }
                return;
            }
            match res {
                Ok(path) => {
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: true,
                        payload: json!({
                            "ok": true,
                            "path": path.to_string_lossy().to_string(),
                        }),
                    });
                }
                Err(err) => {
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id,
                        ok: false,
                        payload: Value::String(err),
                    });
                }
            }
        });
    }

    pub fn find_in_page<W: AsWebViewRef + ?Sized>(
        webview: &W,
        tab_id: String,
        query: &str,
        forward: bool,
        match_case: bool,
        find_next: bool,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let script = build_find_in_page_script(query, forward, match_case, find_next);

        // SAFETY: Runs find-in-page script on a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            if let Some(core) = webview.wv_core() {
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
        let _ = webview.wv_eval(
            r#"(() => {
              const clearWin = (w) => {
                try {
                  if (w.CSS && w.CSS.highlights) {
                    w.CSS.highlights.delete('aether-find');
                    w.CSS.highlights.delete('aether-find-active');
                  }
                  w.getSelection()?.removeAllRanges();
                } catch (_) {}
              };
              const st = window.__aetherFind;
              clearWin(window);
              if (st && Array.isArray(st.wins)) {
                for (const w of st.wins) { if (w) clearWin(w); }
              }
              window.__aetherFind = null;
            })();"#,
        );
    }

    pub fn capture_screenshot_with_done_opt<W: AsWebViewRef + ?Sized, F>(
        webview: &W,
        save_to_disk: bool,
        on_done: F,
    ) where
        F: FnOnce(Result<(PathBuf, String, u32, u32), String>) + Send + 'static,
    {
        let slot: std::sync::Arc<std::sync::Mutex<Option<F>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Some(on_done)));
        let finish = |slot: &std::sync::Arc<std::sync::Mutex<Option<F>>>,
                      res: Result<(PathBuf, String, u32, u32), String>| {
            if let Some(cb) = slot.lock().ok().and_then(|mut g| g.take()) {
                cb(res);
            }
        };

        // SAFETY: Allocates an HGLOBAL-backed `IStream` and invokes `ICoreWebView2::CapturePreview` on the UI STA thread.
        unsafe {
            let Some(core) = webview.wv_core() else {
                finish(&slot, Err("WebView2 CoreWebView2 unavailable".to_string()));
                return;
            };
            let Ok(stream) = CreateStreamOnHGlobal(Default::default(), true) else {
                finish(
                    &slot,
                    Err("Failed to allocate screenshot stream".to_string()),
                );
                return;
            };

            let stream_clone = stream.clone();
            let cb_slot = std::sync::Arc::clone(&slot);
            let handler = CapturePreviewCompletedHandler::create(Box::new(move |hr| {
                if hr.is_err() {
                    if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                        cb(Err(format!("CapturePreview failed (hr={hr:?})")));
                    }
                    return Ok(());
                }
                let bytes = read_exact_istream_bytes(&stream_clone);
                if bytes.is_empty() {
                    if let Some(cb) = cb_slot.lock().ok().and_then(|mut g| g.take()) {
                        cb(Err("CapturePreview returned empty PNG stream".to_string()));
                    }
                    return Ok(());
                }
                let slot_bg = std::sync::Arc::clone(&cb_slot);
                std::thread::spawn(move || {
                    let file_path = if save_to_disk {
                        let dir = dirs::picture_dir()
                            .or_else(dirs::download_dir)
                            .unwrap_or_else(|| PathBuf::from("."))
                            .join("AetherBrowser");
                        let _ = std::fs::create_dir_all(&dir);
                        let path = dir.join(format!(
                            "aether-screenshot-{}.png",
                            aether_core::models::now_millis()
                        ));
                        let _ = std::fs::write(&path, &bytes);
                        path
                    } else {
                        PathBuf::new()
                    };
                    let (width, height) = parse_png_dimensions(&bytes).unwrap_or((0, 0));
                    let data_url = format!(
                        "data:image/png;base64,{}",
                        base64::engine::general_purpose::STANDARD.encode(&bytes)
                    );
                    if let Some(cb) = slot_bg.lock().ok().and_then(|mut g| g.take()) {
                        cb(Ok((file_path, data_url, width, height)));
                    }
                });
                Ok(())
            }));

            if let Err(e) = core.CapturePreview(
                COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                &stream,
                &handler,
            ) {
                finish(&slot, Err(format!("CapturePreview COM call failed: {e}")));
            }
        }
    }

    #[allow(dead_code)]
    pub fn capture_screenshot_with_done<W: AsWebViewRef + ?Sized, F>(webview: &W, on_done: F)
    where
        F: FnOnce(Result<(PathBuf, String, u32, u32), String>) + Send + 'static,
    {
        capture_screenshot_with_done_opt(webview, true, on_done);
    }

    pub fn capture_screenshot_async_opt<W: AsWebViewRef + ?Sized>(
        webview: &W,
        ipc_id: String,
        save_to_disk: bool,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        capture_screenshot_with_done_opt(webview, save_to_disk, move |res| match res {
            Ok((file_path, data_url, width, height)) => {
                let saved_path = if save_to_disk {
                    file_path.to_string_lossy().to_string()
                } else {
                    String::new()
                };
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: json!({
                        "ok": true,
                        "mode": "visible",
                        "savedPath": saved_path,
                        "path": saved_path,
                        "savedToDisk": save_to_disk,
                        "dataUrl": data_url,
                        "width": width,
                        "height": height,
                    }),
                });
            }
            Err(err) => {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: false,
                    payload: Value::String(err),
                });
            }
        });
    }

    #[allow(dead_code)]
    pub fn capture_screenshot_async<W: AsWebViewRef + ?Sized>(
        webview: &W,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        capture_screenshot_async_opt(webview, ipc_id, true, proxy);
    }

    /// XSS-safe Reader Mode extractor: extracts ONLY structured plain-text `{ tag, text }` blocks
    /// inside page JS and performs all HTML tag allowlisting + escaping in trusted Rust!
    pub fn extract_reader_content_async<W: AsWebViewRef + ?Sized>(
        webview: &W,
        tab_id: String,
        url: String,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let script = r#"(() => {
  const title = document.querySelector('h1')?.textContent?.trim() || document.title || '';
  const byline = document.querySelector('meta[name="author"]')?.getAttribute('content')
    || document.querySelector('[rel="author"], .author, .byline')?.textContent?.trim() || '';
  const siteName = document.querySelector('meta[property="og:site_name"]')?.getAttribute('content') || location.hostname;
  const root = document.querySelector('article, main, [role="main"]') || document.body;
  if (!root) return { title, byline, siteName, blocks: [], fallbackText: '' };
  const clone = root.cloneNode(true);
  clone.querySelectorAll('script, style, nav, footer, aside, iframe, form, button, svg, noscript, [aria-hidden="true"]').forEach(el => el.remove());
  const nodes = Array.from(clone.querySelectorAll('h1,h2,h3,h4,p,blockquote,pre,li'));
  const blocks = [];
  for (const el of nodes) {
    if (blocks.length >= 600) break;
    const txt = (el.textContent || '').trim();
    if (txt.length < 20 && !/^H[1-4]$/.test(el.tagName)) continue;
    blocks.push({ tag: el.tagName.toLowerCase(), text: txt.slice(0, 8000) });
  }
  if (blocks.length < 3) {
    const leafCandidates = Array.from(clone.querySelectorAll('div, section'));
    for (const el of leafCandidates) {
      if (blocks.length >= 600) break;
      if (el.querySelector('p, div, article, section, ul, ol')) continue;
      const txt = (el.textContent || '').trim();
      if (txt.length < 40) continue;
      blocks.push({ tag: 'p', text: txt.slice(0, 8000) });
    }
  }
  const fallbackText = (clone.textContent || '').trim().slice(0, 15000);
  return { title, byline, siteName, blocks, fallbackText };
})()"#;

        // SAFETY: Runs reader-mode DOM extraction script on a live `ICoreWebView2` on the UI STA thread.
        unsafe {
            let Some(core) = webview.wv_core() else {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: false,
                    payload: Value::String("WebView2 CoreWebView2 unavailable".to_string()),
                });
                return;
            };
            let script_h = HSTRING::from(script);
            let err_ipc_id = ipc_id.clone();
            let err_proxy = proxy.clone();
            let handler = ExecuteScriptCompletedHandler::create(Box::new(move |hr, raw| {
                if hr.is_err() {
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id.clone(),
                        ok: false,
                        payload: Value::String(format!(
                            "Reader extraction script failed (hr={hr:?})"
                        )),
                    });
                    return Ok(());
                }
                let val: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                let title = val
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let byline = val
                    .get("byline")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                let site_name = val
                    .get("siteName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();

                let mut clean_blocks: Vec<Value> = Vec::new();
                let mut html_parts: Vec<String> = Vec::new();
                let mut text_parts: Vec<String> = Vec::new();

                if let Some(arr) = val.get("blocks").and_then(|v| v.as_array()) {
                    for b in arr.iter().take(600) {
                        let raw_tag = b
                            .get("tag")
                            .and_then(|v| v.as_str())
                            .unwrap_or("p")
                            .to_ascii_lowercase();
                        let safe_tag = match raw_tag.as_str() {
                            "h1" | "h2" | "h3" | "h4" | "p" | "blockquote" | "pre" | "li" => {
                                raw_tag.as_str()
                            }
                            _ => "p",
                        };
                        let text = b.get("text").and_then(|v| v.as_str()).unwrap_or("").trim();
                        if text.is_empty() {
                            continue;
                        }
                        clean_blocks.push(json!({ "tag": safe_tag, "text": text }));
                        text_parts.push(text.to_string());
                        html_parts.push(format!("<{safe_tag}>{}</{safe_tag}>", escape_html(text)));
                    }
                }

                let text_content = if !text_parts.is_empty() {
                    text_parts.join("\n\n")
                } else {
                    val.get("fallbackText")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string()
                };
                let content_html = if !html_parts.is_empty() {
                    html_parts.join("\n")
                } else if !text_content.is_empty() {
                    format!("<p>{}</p>", escape_html(&text_content))
                } else {
                    String::new()
                };
                let words = text_content.split_whitespace().count();
                let excerpt = text_parts
                    .first()
                    .map(|s| s.chars().take(220).collect::<String>());

                let payload = json!({
                    "tabId": tab_id,
                    "url": url,
                    "title": title,
                    "byline": byline,
                    "siteName": site_name,
                    "excerpt": excerpt,
                    "blocks": clean_blocks,
                    "contentHtml": content_html,
                    "textContent": text_content,
                    "wordCount": words,
                    "readingTimeMinutes": (words / 220).max(1),
                });

                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id.clone(),
                    ok: true,
                    payload,
                });
                Ok(())
            }));
            if let Err(e) = core.ExecuteScript(&script_h, &handler) {
                let _ = err_proxy.send_event(UserEvent::ResolveIpc {
                    id: err_ipc_id,
                    ok: false,
                    payload: Value::String(format!("Reader ExecuteScript COM call failed: {e}")),
                });
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;

    pub fn apply_network_throttle_cdp<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _enabled: bool,
        _download_kbps: u64,
        _upload_kbps: u64,
    ) -> bool {
        false
    }
    pub fn collect_garbage_cdp<W: AsWebViewRef + ?Sized>(_webview: &W) -> bool {
        false
    }
    #[allow(dead_code)]
    pub fn clear_origin_storage_cdp<W: AsWebViewRef + ?Sized>(_webview: &W, _origin: &str) -> bool {
        false
    }
    pub fn clear_origin_storage_cdp_with_done<W: AsWebViewRef + ?Sized, F>(
        _webview: &W,
        _origin: &str,
        on_done: F,
    ) -> bool
    where
        F: FnOnce(bool) + Send + 'static,
    {
        on_done(false);
        false
    }
    pub fn capture_fullpage_screenshot_cdp<W: AsWebViewRef + ?Sized, F>(_webview: &W, callback: F)
    where
        F: FnOnce(Option<Vec<u8>>) + Send + 'static,
    {
        callback(None);
    }
    pub fn capture_region_screenshot_cdp<W: AsWebViewRef + ?Sized, F>(
        _webview: &W,
        _clip: ScreenshotClip,
        callback: F,
    ) where
        F: FnOnce(Option<Vec<u8>>) + Send + 'static,
    {
        callback(None);
    }
    pub fn extract_translatable_nodes_async<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        tab_id: String,
        _target_lang: String,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let _ = proxy.send_event(UserEvent::TranslateDomExtractFailed { tab_id, ipc_id });
    }
    pub fn apply_translated_nodes<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _translations: &[String],
    ) {
    }
    pub fn restore_translated_nodes<W: AsWebViewRef + ?Sized>(_webview: &W) {}
    pub fn print_to_pdf_with_done<W: AsWebViewRef + ?Sized, F>(
        _webview: &W,
        _download_dir: PathBuf,
        on_done: F,
    ) where
        F: FnOnce(Result<PathBuf, String>) + Send + 'static,
    {
        on_done(Err("PrintToPdf is only supported on Windows".to_string()));
    }
    pub fn print_to_pdf_async<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _download_dir: PathBuf,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: false,
            payload: Value::String("PrintToPdf is only supported on Windows".to_string()),
        });
    }
    pub fn find_in_page<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _tab_id: String,
        _query: &str,
        _forward: bool,
        _match_case: bool,
        _find_next: bool,
        _proxy: EventLoopProxy<UserEvent>,
    ) {
    }
    pub fn stop_find<W: AsWebViewRef + ?Sized>(_webview: &W) {}
    pub fn capture_screenshot_with_done_opt<W: AsWebViewRef + ?Sized, F>(
        _webview: &W,
        _save_to_disk: bool,
        on_done: F,
    ) where
        F: FnOnce(Result<(PathBuf, String, u32, u32), String>) + Send + 'static,
    {
        on_done(Err(
            "CapturePreview is only supported on Windows".to_string()
        ));
    }
    #[allow(dead_code)]
    pub fn capture_screenshot_with_done<W: AsWebViewRef + ?Sized, F>(_webview: &W, on_done: F)
    where
        F: FnOnce(Result<(PathBuf, String, u32, u32), String>) + Send + 'static,
    {
        capture_screenshot_with_done_opt(_webview, true, on_done);
    }
    pub fn capture_screenshot_async_opt<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        ipc_id: String,
        _save_to_disk: bool,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: false,
            payload: Value::String("CapturePreview is only supported on Windows".to_string()),
        });
    }
    #[allow(dead_code)]
    pub fn capture_screenshot_async<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        capture_screenshot_async_opt(_webview, ipc_id, true, proxy);
    }
    pub fn extract_reader_content_async<W: AsWebViewRef + ?Sized>(
        _webview: &W,
        _tab_id: String,
        _url: String,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: false,
            payload: Value::String("Reader extraction unavailable".to_string()),
        });
    }
}

#[allow(unused_imports)]
pub use imp::{
    apply_network_throttle_cdp, apply_translated_nodes, capture_fullpage_screenshot_cdp,
    capture_region_screenshot_cdp, capture_screenshot_async, capture_screenshot_async_opt,
    capture_screenshot_with_done, capture_screenshot_with_done_opt, clear_origin_storage_cdp,
    clear_origin_storage_cdp_with_done, collect_garbage_cdp, extract_reader_content_async,
    extract_translatable_nodes_async, find_in_page, print_to_pdf_async, print_to_pdf_with_done,
    restore_translated_nodes, stop_find,
};

#[cfg(test)]
mod tests {
    use super::{
        build_cdp_capture_screenshot_params, build_clear_origin_storage_cdp_params,
        build_find_in_page_script, parse_png_dimensions,
    };
    use aether_core::models::ScreenshotClip;
    use serde_json::Value;

    #[test]
    fn cdp_clear_origin_storage_params_validate_and_canonicalize() {
        let params_raw = build_clear_origin_storage_cdp_params("https://Example.com/some/path?q=1")
            .expect("http/https origin should be accepted");
        let parsed: Value = serde_json::from_str(&params_raw).expect("valid cdp json");
        assert_eq!(parsed["origin"], "https://example.com");
        assert_eq!(
            parsed["storageTypes"],
            "cookies,local_storage,indexeddb,cache_storage,service_workers"
        );

        assert!(build_clear_origin_storage_cdp_params("").is_none());
        assert!(build_clear_origin_storage_cdp_params("javascript:alert(1)").is_none());
        assert!(build_clear_origin_storage_cdp_params("aether://settings").is_none());
    }

    #[test]
    fn png_ihdr_dimensions_and_region_clip_params_parse_accurately() {
        let mut fake_png = vec![0u8; 32];
        fake_png[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        fake_png[12..16].copy_from_slice(b"IHDR");
        fake_png[16..20].copy_from_slice(&1280u32.to_be_bytes());
        fake_png[20..24].copy_from_slice(&720u32.to_be_bytes());
        assert_eq!(parse_png_dimensions(&fake_png), Some((1280, 720)));
        assert_eq!(parse_png_dimensions(&fake_png[..10]), None);

        let params: Value = serde_json::from_str(&build_cdp_capture_screenshot_params(
            Some(ScreenshotClip {
                x: 10,
                y: 20,
                width: 320,
                height: 180,
            }),
            false,
        ))
        .unwrap();
        assert_eq!(params["format"], "png");
        assert_eq!(params["clip"]["x"], 10);
        assert_eq!(params["clip"]["y"], 20);
        assert_eq!(params["clip"]["width"], 320);
        assert_eq!(params["clip"]["height"], 180);
        assert_eq!(params["clip"]["scale"], 1);
    }

    #[test]
    fn find_in_page_script_supports_5000_matches_shadow_dom_and_same_origin_iframes() {
        let script = build_find_in_page_script("aether", true, false, false);
        assert!(script.contains("const MAX_MATCHES = 5000;"));
        assert!(!script.contains("ranges.length < 500)"));
        assert!(script.contains("n.shadowRoot"));
        assert!(script.contains("n.contentDocument"));
        assert!(script.contains("CSS.highlights"));
        assert!(script.contains("window.__aetherFind"));
    }
}
