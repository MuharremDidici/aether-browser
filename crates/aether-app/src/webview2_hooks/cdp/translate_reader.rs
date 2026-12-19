use super::super::{escape_html, AsWebViewRef};
use crate::events::UserEvent;
use serde_json::{json, Value};
use tao::event_loop::EventLoopProxy;
use webview2_com::ExecuteScriptCompletedHandler;
use windows::core::HSTRING;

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
                let _ = proxy.send_event(UserEvent::TranslateDomExtractFailed { tab_id, ipc_id });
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
                    payload: Value::String(format!("Reader extraction script failed (hr={hr:?})")),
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
