//! Chrome DevTools Protocol (CDP), page extraction, capture, print-to-PDF, and find-in-page hooks.

use super::escape_html;
use crate::events::UserEvent;
use aether_core::models::ScreenshotClip;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tao::event_loop::EventLoopProxy;
use wry::WebView;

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
    use wry::WebViewExtWindows;

    /// Reads the exact byte payload from an `IStream` using `IStream::Stat().cbSize`
    /// (prevents trailing uninitialized `GlobalSize` padding bytes in PNG/JPEG captures).
    fn read_exact_istream_bytes(stream: &IStream) -> Vec<u8> {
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

    /// Applies real Opera GX+ per-tab network throttling via Chrome DevTools Protocol
    /// (`Network.enable` + `Network.emulateNetworkConditions`).
    pub fn apply_network_throttle_cdp(
        webview: &WebView,
        enabled: bool,
        download_kbps: u64,
        upload_kbps: u64,
    ) -> bool {
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                return false;
            };
            let _ = core.CallDevToolsProtocolMethod(w!("Network.enable"), w!("{}"), None);
            let dl_bps: i64 = if enabled && download_kbps > 0 {
                (download_kbps.saturating_mul(1024)) as i64
            } else {
                -1
            };
            let ul_bps: i64 = if enabled && upload_kbps > 0 {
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
    /// via CDP `Storage.clearDataForOrigin` for Forgetful Browsing.
    pub fn clear_origin_storage_cdp(webview: &WebView, origin: &str) -> bool {
        let Some(params) = build_clear_origin_storage_cdp_params(origin) else {
            return false;
        };
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                return false;
            };
            let params_h = HSTRING::from(params);
            core.CallDevToolsProtocolMethod(w!("Storage.clearDataForOrigin"), &params_h, None)
                .is_ok()
        }
    }

    /// Captures a PNG screenshot via CDP `Page.captureScreenshot` with optional `clip` or
    /// `captureBeyondViewport`, delivering decoded PNG bytes to `callback`.
    fn capture_screenshot_cdp<F>(
        webview: &WebView,
        clip: Option<ScreenshotClip>,
        capture_beyond_viewport: bool,
        callback: F,
    ) where
        F: FnOnce(Option<Vec<u8>>) + Send + 'static,
    {
        let cb_slot = Arc::new(Mutex::new(Some(callback)));
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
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
                            .and_then(|b64| base64::engine::general_purpose::STANDARD.decode(b64).ok())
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
    pub fn capture_fullpage_screenshot_cdp<F>(webview: &WebView, callback: F)
    where
        F: FnOnce(Option<Vec<u8>>) + Send + 'static,
    {
        capture_screenshot_cdp(webview, None, true, callback);
    }

    /// Captures a clipped region PNG screenshot via CDP `Page.captureScreenshot`.
    pub fn capture_region_screenshot_cdp<F>(
        webview: &WebView,
        clip: ScreenshotClip,
        callback: F,
    ) where
        F: FnOnce(Option<Vec<u8>>) + Send + 'static,
    {
        capture_screenshot_cdp(webview, Some(clip), false, callback);
    }

    pub fn extract_translatable_nodes_async(
        webview: &WebView,
        tab_id: String,
        target_lang: String,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let script = r#"(() => {
  const SKIP = new Set(['SCRIPT','STYLE','NOSCRIPT','CODE','PRE','TEXTAREA','INPUT','SVG','MATH','KBD']);
  if (!window.__aetherOrigText) window.__aetherOrigText = new WeakMap();
  const nodes = [];
  const texts = [];
  const walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT);
  let n;
  while ((n = walker.nextNode()) && nodes.length < 400) {
    const parent = n.parentElement;
    if (!parent || SKIP.has(parent.tagName)) continue;
    if (parent.closest && parent.closest('script,style,code,pre,textarea,input,svg,[contenteditable="true"]')) continue;
    const orig = window.__aetherOrigText.has(n) ? window.__aetherOrigText.get(n) : (n.nodeValue || '');
    const trimmed = orig.trim();
    if (trimmed.length < 2 || /^[\d\s\p{P}\p{S}]+$/u.test(trimmed)) continue;
    if (!window.__aetherOrigText.has(n)) window.__aetherOrigText.set(n, orig);
    nodes.push(n);
    texts.push(trimmed);
  }
  window.__aetherTransNodes = nodes;
  return texts;
})()"#;

        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                let _ = proxy.send_event(UserEvent::TranslateDomExtractFailed { tab_id, ipc_id });
                return;
            };
            let script_h = HSTRING::from(script);
            let err_tab_id = tab_id.clone();
            let err_ipc_id = ipc_id.clone();
            let err_proxy = proxy.clone();
            let handler = ExecuteScriptCompletedHandler::create(Box::new(move |hr, raw| {
                if hr.is_err() {
                    let _ = proxy.send_event(UserEvent::TranslateDomExtractFailed {
                        tab_id,
                        ipc_id,
                    });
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

    pub fn apply_translated_nodes(webview: &WebView, translations: &[String]) {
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
        let _ = webview.evaluate_script(&script);
    }

    pub fn restore_translated_nodes(webview: &WebView) {
        let _ = webview.evaluate_script(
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

    pub fn print_to_pdf_async(
        webview: &WebView,
        download_dir: PathBuf,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: json!({ "ok": false, "path": Value::Null }),
                });
                return;
            };
            let Ok(core7) = core.cast::<ICoreWebView2_7>() else {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: json!({ "ok": false, "path": Value::Null }),
                });
                return;
            };
            let _ = std::fs::create_dir_all(&download_dir);
            let pdf_path =
                download_dir.join(format!("aether-page-{}.pdf", aether_core::models::now_millis()));
            let path_str = pdf_path.to_string_lossy().to_string();
            let path_h = HSTRING::from(&path_str);
            let handler = PrintToPdfCompletedHandler::create(Box::new(move |hr, ok| {
                let success = hr.is_ok() && ok;
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id.clone(),
                    ok: true,
                    payload: json!({
                        "ok": success,
                        "path": if success { Value::String(path_str.clone()) } else { Value::Null },
                    }),
                });
                Ok(())
            }));
            let _ = core7.PrintToPdf(&path_h, None, &handler);
        }
    }

    pub fn find_in_page(
        webview: &WebView,
        tab_id: String,
        query: &str,
        forward: bool,
        match_case: bool,
        find_next: bool,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let q_json = serde_json::to_string(query).unwrap_or_else(|_| "\"\"".into());
        let script = format!(
            r#"(() => {{
  const query = {q_json};
  const forward = {forward};
  const matchCase = {match_case};
  const findNext = {find_next};
  const clearMarks = () => {{
    document.querySelectorAll('mark[data-aether-find="1"]').forEach(m => {{
      const p = m.parentNode;
      if (p) {{ p.replaceChild(document.createTextNode(m.textContent || ''), m); p.normalize(); }}
    }});
  }};
  if (!query) {{ clearMarks(); window.__aetherFind = null; return {{ activeMatchOrdinal: 0, matches: 0 }}; }}
  const state = window.__aetherFind;
  if (!findNext || !state || state.query !== query || state.matchCase !== matchCase) {{
    clearMarks();
    const needle = matchCase ? query : query.toLowerCase();
    const marks = [];
    const walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT);
    const nodes = [];
    let n;
    while ((n = walker.nextNode())) {{
      const tag = n.parentElement?.tagName;
      if (!tag || /^(SCRIPT|STYLE|NOSCRIPT|TEXTAREA|INPUT|MARK)$/i.test(tag)) continue;
      if ((matchCase ? n.nodeValue : n.nodeValue.toLowerCase()).includes(needle)) nodes.push(n);
    }}
    for (const node of nodes) {{
      if (marks.length >= 500) break;
      const text = node.nodeValue || '';
      const hay = matchCase ? text : text.toLowerCase();
      let idx = 0, pos;
      const frag = document.createDocumentFragment();
      while ((pos = hay.indexOf(needle, idx)) !== -1 && marks.length < 500) {{
        if (pos > idx) frag.appendChild(document.createTextNode(text.slice(idx, pos)));
        const mark = document.createElement('mark');
        mark.setAttribute('data-aether-find', '1');
        mark.style.cssText = 'background:#f59e0b;color:#000;border-radius:2px;padding:0 1px;';
        mark.textContent = text.slice(pos, pos + query.length);
        frag.appendChild(mark);
        marks.push(mark);
        idx = pos + query.length;
      }}
      if (idx < text.length) frag.appendChild(document.createTextNode(text.slice(idx)));
      node.parentNode?.replaceChild(frag, node);
    }}
    window.__aetherFind = {{ query, matchCase, marks, index: marks.length > 0 ? 0 : -1 }};
  }} else if (state.marks.length > 0) {{
    state.index = forward
      ? (state.index + 1) % state.marks.length
      : (state.index - 1 + state.marks.length) % state.marks.length;
  }}
  const st = window.__aetherFind;
  if (st && st.marks.length > 0 && st.index >= 0) {{
    st.marks.forEach((m, i) => {{
      m.style.background = i === st.index ? '#6366f1' : '#f59e0b';
      m.style.color = i === st.index ? '#fff' : '#000';
    }});
    st.marks[st.index].scrollIntoView({{ behavior: 'smooth', block: 'center' }});
    return {{ activeMatchOrdinal: st.index + 1, matches: st.marks.length }};
  }}
  return {{ activeMatchOrdinal: 0, matches: 0 }};
}})()"#
        );

        unsafe {
            if let Ok(core) = webview.controller().CoreWebView2() {
                let script_h = HSTRING::from(script);
                let handler = ExecuteScriptCompletedHandler::create(Box::new(move |_hr, raw| {
                    let parsed: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                    let active = parsed
                        .get("activeMatchOrdinal")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
                    let matches = parsed
                        .get("matches")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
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

    pub fn stop_find(webview: &WebView) {
        let _ = webview.evaluate_script(
            r#"document.querySelectorAll('mark[data-aether-find="1"]').forEach(m => {
              const p = m.parentNode;
              if (p) { p.replaceChild(document.createTextNode(m.textContent || ''), m); p.normalize(); }
            }); window.__aetherFind = null;"#,
        );
    }

    pub fn capture_screenshot_async(
        webview: &WebView,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: Value::Null,
                });
                return;
            };
            let Ok(stream) = CreateStreamOnHGlobal(Default::default(), true) else {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: Value::Null,
                });
                return;
            };

            let stream_clone = stream.clone();
            let handler = CapturePreviewCompletedHandler::create(Box::new(move |hr| {
                if hr.is_err() {
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id.clone(),
                        ok: true,
                        payload: Value::Null,
                    });
                    return Ok(());
                }
                let bytes = read_exact_istream_bytes(&stream_clone);
                if bytes.is_empty() {
                    let _ = proxy.send_event(UserEvent::ResolveIpc {
                        id: ipc_id.clone(),
                        ok: true,
                        payload: Value::Null,
                    });
                    return Ok(());
                }
                let dir = dirs::picture_dir()
                    .or_else(dirs::download_dir)
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join("AetherBrowser");
                let _ = std::fs::create_dir_all(&dir);
                let file_path = dir.join(format!(
                    "aether-screenshot-{}.png",
                    aether_core::models::now_millis()
                ));
                let _ = std::fs::write(&file_path, &bytes);
                let (width, height) = parse_png_dimensions(&bytes).unwrap_or((0, 0));
                let data_url = format!(
                    "data:image/png;base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(&bytes)
                );
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id.clone(),
                    ok: true,
                    payload: json!({
                        "ok": true,
                        "mode": "visible",
                        "savedPath": file_path.to_string_lossy().to_string(),
                        "dataUrl": data_url,
                        "width": width,
                        "height": height,
                    }),
                });
                Ok(())
            }));

            let _ = core.CapturePreview(
                COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                &stream,
                &handler,
            );
        }
    }

    /// XSS-safe Reader Mode extractor: extracts ONLY structured plain-text `{ tag, text }` blocks
    /// inside page JS and performs all HTML tag allowlisting + escaping in trusted Rust!
    pub fn extract_reader_content_async(
        webview: &WebView,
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
  const fallbackText = (clone.textContent || '').trim().slice(0, 15000);
  return { title, byline, siteName, blocks, fallbackText };
})()"#;

        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                let _ = proxy.send_event(UserEvent::ResolveIpc {
                    id: ipc_id,
                    ok: true,
                    payload: Value::Null,
                });
                return;
            };
            let script_h = HSTRING::from(script);
            let handler = ExecuteScriptCompletedHandler::create(Box::new(move |_hr, raw| {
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
                        let text = b
                            .get("text")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim();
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
            let _ = core.ExecuteScript(&script_h, &handler);
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;

    pub fn apply_network_throttle_cdp(
        _webview: &WebView,
        _enabled: bool,
        _download_kbps: u64,
        _upload_kbps: u64,
    ) -> bool {
        false
    }
    pub fn clear_origin_storage_cdp(_webview: &WebView, _origin: &str) -> bool {
        false
    }
    pub fn capture_fullpage_screenshot_cdp<F>(_webview: &WebView, callback: F)
    where
        F: FnOnce(Option<Vec<u8>>) + Send + 'static,
    {
        callback(None);
    }
    pub fn capture_region_screenshot_cdp<F>(
        _webview: &WebView,
        _clip: ScreenshotClip,
        callback: F,
    ) where
        F: FnOnce(Option<Vec<u8>>) + Send + 'static,
    {
        callback(None);
    }
    pub fn extract_translatable_nodes_async(
        _webview: &WebView,
        tab_id: String,
        _target_lang: String,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let _ = proxy.send_event(UserEvent::TranslateDomExtractFailed { tab_id, ipc_id });
    }
    pub fn apply_translated_nodes(_webview: &WebView, _translations: &[String]) {}
    pub fn restore_translated_nodes(_webview: &WebView) {}
    pub fn print_to_pdf_async(
        _webview: &WebView,
        _download_dir: PathBuf,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: true,
            payload: json!({ "ok": false, "path": Value::Null }),
        });
    }
    pub fn find_in_page(
        _webview: &WebView,
        _tab_id: String,
        _query: &str,
        _forward: bool,
        _match_case: bool,
        _find_next: bool,
        _proxy: EventLoopProxy<UserEvent>,
    ) {
    }
    pub fn stop_find(_webview: &WebView) {}
    pub fn capture_screenshot_async(
        _webview: &WebView,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: true,
            payload: Value::Null,
        });
    }
    pub fn extract_reader_content_async(
        _webview: &WebView,
        _tab_id: String,
        _url: String,
        ipc_id: String,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        let _ = proxy.send_event(UserEvent::ResolveIpc {
            id: ipc_id,
            ok: true,
            payload: Value::Null,
        });
    }
}

pub use imp::{
    apply_network_throttle_cdp, apply_translated_nodes, capture_fullpage_screenshot_cdp,
    capture_region_screenshot_cdp, capture_screenshot_async, clear_origin_storage_cdp,
    extract_reader_content_async, extract_translatable_nodes_async, find_in_page,
    print_to_pdf_async, restore_translated_nodes, stop_find,
};

#[cfg(test)]
mod tests {
    use super::{
        build_cdp_capture_screenshot_params, build_clear_origin_storage_cdp_params,
        parse_png_dimensions,
    };
    use aether_core::models::ScreenshotClip;
    use serde_json::Value;

    #[test]
    fn cdp_clear_origin_storage_params_validate_and_canonicalize() {
        let params_raw =
            build_clear_origin_storage_cdp_params("https://Example.com/some/path?q=1")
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
}
