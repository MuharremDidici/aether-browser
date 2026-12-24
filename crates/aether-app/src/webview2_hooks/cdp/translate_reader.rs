//! Page translation, AI DOM extraction, Aether Work link extraction, and Reader Mode scripts.
//!
//! # Security Trust Boundary (WebView2 Main-World `ExecuteScript`)
//! WebView2 `ICoreWebView2::ExecuteScript` runs in the page's main JavaScript world (not an
//! isolated content-script world). Using a non-global `Symbol()` + closure-isolated controller
//! stored behind a non-enumerable per-job CSPRNG property avoids `Symbol.for(...)` global
//! symbol registry exposure and `window.__aether*` collisions, but does not prevent a fully
//! hostile page from hooking DOM APIs prior to injection. Accordingly, all security-critical
//! validation (HTML escaping in Reader Mode, URL allowlisting, payload caps, and JSON parsing)
//! is enforced in trusted Rust, and injected scripts never use `innerHTML`/`DOMParser` sinks.

use super::super::{escape_html, AsWebViewRef};
use super::{PageTranslateApplyItem, PageTranslateExtractPayload, WorkExtractedLink};
use crate::events::UserEvent;
use crate::translator::TranslateRenderMode;
use serde_json::{json, Value};
use tao::event_loop::EventLoopProxy;
use webview2_com::ExecuteScriptCompletedHandler;
use windows::core::HSTRING;

/// Parses the JSON output returned by WebView2 `ExecuteScript` for segment extraction.
/// Returns `Err` on `"null"` (JS exception) or malformed payloads instead of silently yielding empty lists.
pub(crate) fn parse_extract_result_json(raw: &str) -> Result<PageTranslateExtractPayload, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "null" || trimmed == "undefined" {
        return Err("Page translation extractor returned no data.".to_string());
    }
    let val: Value =
        serde_json::from_str(trimmed).map_err(|e| format!("Invalid extractor JSON: {e}"))?;
    if !val.is_object() {
        return Err("Page translation extractor returned unexpected payload type.".to_string());
    }
    serde_json::from_value(val).map_err(|e| format!("Malformed extractor payload: {e}"))
}

/// Builds the closure-scoped XSS-safe page translation controller + segment extractor script.
/// Uses a non-global `Symbol()` + closure-isolated controller exposed only through a frozen
/// non-enumerable per-job CSPRNG property on `document` — zero `Symbol.for(...)`, zero
/// `window.__aether*` globals, zero `innerHTML`, zero `outerHTML`, zero `insertAdjacentHTML`,
/// and zero `DOMParser`.
pub(crate) fn build_extract_segments_script(
    secret: &str,
    mode: TranslateRenderMode,
    incremental: bool,
) -> String {
    let secret_json = serde_json::to_string(secret).unwrap_or_else(|_| "\"\"".into());
    let mode_json = serde_json::to_string(mode.as_str()).unwrap_or_else(|_| "\"replace\"".into());
    let inc_literal = if incremental { "true" } else { "false" };
    format!(
        r#"(() => {{
  const STORE_KEY = '_' + {secret_json};
  const SKIP_TAGS = new Set([
    'SCRIPT','STYLE','NOSCRIPT','CODE','PRE','TEXTAREA','INPUT','SELECT','OPTION',
    'SVG','MATH','KBD','SAMP','VAR','IFRAME','OBJECT','EMBED','CANVAS','AUDIO','VIDEO','TEMPLATE','HEAD'
  ]);
  const INLINE_TAGS = new Set([
    'A','B','STRONG','EM','I','SPAN','SMALL','MARK','U','S','SUB','SUP','ABBR','CITE','Q','TIME'
  ]);
  const INLINE_LOWER = new Set(Array.from(INLINE_TAGS, t => t.toLowerCase()));
  const BLOCK_TAGS = new Set([
    'P','H1','H2','H3','H4','H5','H6','LI','TD','TH','FIGCAPTION','BLOCKQUOTE',
    'DT','DD','LABEL','LEGEND','SUMMARY','CAPTION','BUTTON'
  ]);
  const MAX_SEGMENTS = 2500;
  const MAX_TOTAL_CHARS = 150000;
  const CJK_RE = /[\u3040-\u30ff\u3400-\u4dbf\u4e00-\u9fff\uac00-\ud7af\uf900-\ufaff]/;
  const LETTERS_2_RE = /\p{{L}}.*\p{{L}}/u;
  const URL_RE = /^(?:https?:\/\/|www\.)\S+$/i;
  const EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
  const ATTR_NAMES = ['placeholder', 'alt', 'aria-label', 'title'];
  const STYLE_ATTR = 'data-aether-trans-style';
  const TRANS_ATTR = 'data-aether-trans';

  function isTranslatable(raw) {{
    const s = (raw || '').trim();
    if (!s) return false;
    if (URL_RE.test(s) || EMAIL_RE.test(s)) return false;
    return CJK_RE.test(s) || LETTERS_2_RE.test(s);
  }}

  function escText(s) {{
    return s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  }}

  function decodeEntities(raw) {{
    return raw.replace(/&(#x[0-9a-fA-F]+|#[0-9]+|amp|lt|gt|quot|apos|nbsp);/g, (_, e) => {{
      if (e === 'amp') return '&';
      if (e === 'lt') return '<';
      if (e === 'gt') return '>';
      if (e === 'quot') return '"';
      if (e === 'apos') return "'";
      if (e === 'nbsp') return '\u00a0';
      if (e[0] === '#') {{
        const cp = e[1] === 'x' || e[1] === 'X' ? parseInt(e.slice(2), 16) : parseInt(e.slice(1), 10);
        if (Number.isFinite(cp) && cp > 0 && cp <= 0x10ffff) {{
          try {{ return String.fromCodePoint(cp); }} catch (_) {{ return ''; }}
        }}
      }}
      return '';
    }});
  }}

  function parseSafeTokens(html, maxIdx) {{
    const tokens = [];
    const stack = [];
    const used = new Set();
    let i = 0;
    const len = html.length;
    while (i < len) {{
      const lt = html.indexOf('<', i);
      if (lt === -1) {{
        tokens.push({{ k: 'text', v: decodeEntities(html.slice(i)) }});
        break;
      }}
      if (lt > i) {{
        tokens.push({{ k: 'text', v: decodeEntities(html.slice(i, lt)) }});
      }}
      const gt = html.indexOf('>', lt + 1);
      if (gt === -1) return null;
      const inner = html.slice(lt + 1, gt).trim();
      i = gt + 1;
      if (!inner) return null;
      if (inner[0] === '/') {{
        const tag = inner.slice(1).trim().toLowerCase();
        if (!INLINE_LOWER.has(tag)) return null;
        if (!stack.length || stack[stack.length - 1] !== tag) return null;
        stack.pop();
        tokens.push({{ k: 'close', tag }});
      }} else {{
        const selfClose = inner.endsWith('/');
        const body = selfClose ? inner.slice(0, -1).trim() : inner;
        const m = body.match(/^([a-zA-Z]+)(?:\s+data-i\s*=\s*(?:"(\d+)"|'([0-9]+)'|(\d+)))?$/);
        if (!m) return null;
        const tag = m[1].toLowerCase();
        if (!INLINE_LOWER.has(tag)) return null;
        const rawIdx = m[2] ?? m[3] ?? m[4];
        if (rawIdx === undefined) return null;
        const idx = parseInt(rawIdx, 10);
        if (!Number.isInteger(idx) || idx < 0 || idx >= maxIdx || used.has(idx)) return null;
        used.add(idx);
        tokens.push({{ k: 'open', tag, idx }});
        if (selfClose) {{
          tokens.push({{ k: 'close', tag }});
        }} else {{
          stack.push(tag);
        }}
      }}
    }}
    if (stack.length !== 0 || used.size !== maxIdx) return null;
    return tokens;
  }}

  function stripToPlain(html) {{
    let out = '';
    let i = 0;
    while (i < html.length) {{
      const lt = html.indexOf('<', i);
      if (lt === -1) {{ out += html.slice(i); break; }}
      out += html.slice(i, lt);
      const gt = html.indexOf('>', lt + 1);
      if (gt === -1) {{ out += html.slice(lt); break; }}
      i = gt + 1;
    }}
    return decodeEntities(out).trim();
  }}

  function safeHttpHref(el) {{
    if (!el || el.tagName !== 'A') return null;
    const raw = el.getAttribute('href');
    if (!raw) return null;
    try {{
      const u = new URL(raw, location.href);
      return (u.protocol === 'http:' || u.protocol === 'https:') ? u.href : null;
    }} catch (_) {{
      return null;
    }}
  }}

  function shouldSkipEl(el) {{
    if (!el || el.nodeType !== 1) return true;
    if (SKIP_TAGS.has(el.tagName)) return true;
    if (el.hidden || el.getAttribute(TRANS_ATTR) === '1') return true;
    const trAttr = el.getAttribute('translate');
    if (trAttr && trAttr.toLowerCase() === 'no') return true;
    if (el.classList && el.classList.contains('notranslate')) return true;
    if (el.getAttribute('aria-hidden') === 'true') return true;
    const ce = el.getAttribute('contenteditable');
    if (ce === '' || ce === 'true' || ce === 'plaintext-only') return true;
    try {{
      const cs = getComputedStyle(el);
      if (cs.display === 'none' || cs.visibility === 'hidden') return true;
    }} catch (_) {{}}
    return false;
  }}

  function ensureStyle() {{
    if (document.querySelector('style[' + STYLE_ATTR + '="1"]')) return;
    const st = document.createElement('style');
    st.setAttribute(STYLE_ATTR, '1');
    st.textContent =
      'span[data-aether-trans="1"].aether-tr-block{{display:block;margin-top:0.28em;padding-inline-start:0.55em;border-inline-start:2px solid rgba(99,102,241,0.55);font-size:0.95em;line-height:1.45;opacity:0.94;}}' +
      'span[data-aether-trans="1"].aether-tr-inline{{display:inline;margin-inline-start:0.35em;padding-inline-start:0.35em;border-inline-start:2px solid rgba(99,102,241,0.45);font-size:0.93em;opacity:0.92;}}' +
      'span[data-aether-trans="1"] a{{text-decoration:underline;color:inherit;}}';
    (document.head || document.documentElement).appendChild(st);
  }}

  function removeStyle() {{
    document.querySelectorAll('style[' + STYLE_ATTR + '="1"]').forEach(el => el.remove());
  }}

  function getTier(el, isTitle) {{
    if (isTitle) return 0;
    const vh = window.innerHeight || 900;
    if (!el || !el.getBoundingClientRect) return 2;
    const r = el.getBoundingClientRect();
    if (r.width === 0 && r.height === 0) return 2;
    if (r.bottom >= -50 && r.top <= vh + 50) return 0;
    if (r.bottom >= -vh * 1.5 && r.top <= vh * 2.5) return 1;
    return 2;
  }}

  function createController() {{
    const entries = new Map();
    const seenNodes = new WeakSet();
    const seenBlocks = new WeakSet();
    const seenAttrs = new WeakMap();
    let nextId = 1;
    let totalChars = 0;
    let skippedCount = 0;
    let totalCandidates = 0;
    let titleEntryId = null;
    let currentMode = {mode_json};

    function markAttrSeen(el, name) {{
      let set = seenAttrs.get(el);
      if (!set) {{ set = new Set(); seenAttrs.set(el, set); }}
      if (set.has(name)) return false;
      set.add(name);
      return true;
    }}

    function canSerializeInlineBlock(el) {{
      if (seenBlocks.has(el)) return null;
      let inlineCount = 0;
      let textLen = 0;
      function inspect(node, depth) {{
        if (depth > 3) return false;
        for (const ch of node.childNodes) {{
          if (ch.nodeType === 3) {{
            textLen += (ch.nodeValue || '').length;
            if (textLen > 900) return false;
          }} else if (ch.nodeType === 1) {{
            if (!INLINE_TAGS.has(ch.tagName) || shouldSkipEl(ch)) return false;
            inlineCount++;
            if (inlineCount > 12) return false;
            if (!inspect(ch, depth + 1)) return false;
          }}
        }}
        return true;
      }}
      if (!inspect(el, 0)) return null;
      if (inlineCount === 0) return null;
      const fullText = (el.textContent || '').trim();
      if (!isTranslatable(fullText)) return null;
      return {{ fullText, textLen }};
    }}

    function snapshotInlineBlock(el) {{
      const inlineMap = [];
      const inlineOrigChildren = [];
      const origNodes = Array.from(el.childNodes);
      const origTextValues = new Map();
      function serialize(node) {{
        let out = '';
        for (const ch of node.childNodes) {{
          if (ch.nodeType === 3) {{
            const nv = ch.nodeValue || '';
            origTextValues.set(ch, nv);
            seenNodes.add(ch);
            out += escText(nv);
          }} else if (ch.nodeType === 1 && INLINE_TAGS.has(ch.tagName)) {{
            const idx = inlineMap.length;
            const tag = ch.tagName.toLowerCase();
            inlineMap.push(ch);
            inlineOrigChildren.push(Array.from(ch.childNodes));
            out += '<' + tag + ' data-i="' + idx + '">' + serialize(ch) + '</' + tag + '>';
          }}
        }}
        return out;
      }}
      const html = serialize(el).trim();
      seenBlocks.add(el);
      return {{ html, inlineMap, inlineOrigChildren, origNodes, origTextValues }};
    }}

    function restoreEntry(entry) {{
      if (entry.transEl && entry.transEl.parentNode) {{
        entry.transEl.remove();
      }}
      entry.transEl = null;
      if (entry.kind === 'title') {{
        document.title = entry.orig;
      }} else if (entry.kind === 'attr') {{
        if (entry.el && entry.el.isConnected) entry.el.setAttribute(entry.attrName, entry.orig);
      }} else if (entry.kind === 'text') {{
        if (entry.node) entry.node.nodeValue = entry.orig;
      }} else if (entry.kind === 'html') {{
        if (entry.el) {{
          for (const [tn, val] of entry.origTextValues.entries()) {{
            tn.nodeValue = val;
          }}
          for (let k = 0; k < entry.inlineMap.length; k++) {{
            const childEl = entry.inlineMap[k];
            while (childEl.firstChild) childEl.removeChild(childEl.firstChild);
            for (const c of entry.inlineOrigChildren[k]) childEl.appendChild(c);
          }}
          while (entry.el.firstChild) entry.el.removeChild(entry.el.firstChild);
          for (const n of entry.origNodes) entry.el.appendChild(n);
        }}
      }}
      entry.applied = false;
    }}

    function applyEntry(entry, text, isHtml, mode) {{
      restoreEntry(entry);
      entry.lastText = text;
      entry.lastIsHtml = isHtml;
      if (entry.kind === 'title') {{
        if (mode === 'replace') document.title = text;
        entry.applied = true;
        return;
      }}
      if (entry.kind === 'attr') {{
        if (entry.el && entry.el.isConnected) {{
          const next = mode === 'bilingual' ? (entry.orig + ' / ' + text) : text;
          entry.el.setAttribute(entry.attrName, next);
          entry.applied = true;
        }}
        return;
      }}
      if (entry.kind === 'text') {{
        const lead = (entry.orig.match(/^\s*/)?.[0]) || '';
        const trail = (entry.orig.match(/\s*$/)?.[0]) || '';
        if (mode === 'bilingual') {{
          ensureStyle();
          if (entry.node && entry.node.parentNode) {{
            const sp = document.createElement('span');
            sp.setAttribute(TRANS_ATTR, '1');
            sp.setAttribute('dir', 'auto');
            sp.className = 'aether-tr-inline';
            sp.textContent = text;
            entry.node.parentNode.insertBefore(sp, entry.node.nextSibling);
            entry.transEl = sp;
            entry.applied = true;
          }}
        }} else if (entry.node) {{
          entry.node.nodeValue = lead + text + trail;
          entry.applied = true;
        }}
        return;
      }}
      if (entry.kind === 'html' && entry.el) {{
        const tokens = isHtml ? parseSafeTokens(text, entry.inlineMap.length) : null;
        if (mode === 'bilingual') {{
          ensureStyle();
          const sp = document.createElement('span');
          sp.setAttribute(TRANS_ATTR, '1');
          sp.setAttribute('dir', 'auto');
          sp.className = 'aether-tr-block';
          if (tokens) {{
            const stack = [sp];
            for (const tok of tokens) {{
              const parent = stack[stack.length - 1];
              if (tok.k === 'text') {{
                parent.appendChild(document.createTextNode(tok.v));
              }} else if (tok.k === 'open') {{
                const clone = document.createElement(tok.tag);
                const href = safeHttpHref(entry.inlineMap[tok.idx]);
                if (href) clone.setAttribute('href', href);
                parent.appendChild(clone);
                stack.push(clone);
              }} else if (tok.k === 'close' && stack.length > 1) {{
                stack.pop();
              }}
            }}
          }} else {{
            sp.textContent = stripToPlain(text);
          }}
          entry.el.appendChild(sp);
          entry.transEl = sp;
          entry.applied = true;
        }} else {{
          if (tokens) {{
            for (const childEl of entry.inlineMap) {{
              while (childEl.firstChild) childEl.removeChild(childEl.firstChild);
            }}
            while (entry.el.firstChild) entry.el.removeChild(entry.el.firstChild);
            const stack = [entry.el];
            for (const tok of tokens) {{
              const parent = stack[stack.length - 1];
              if (tok.k === 'text') {{
                parent.appendChild(document.createTextNode(tok.v));
              }} else if (tok.k === 'open') {{
                const live = entry.inlineMap[tok.idx];
                parent.appendChild(live);
                stack.push(live);
              }} else if (tok.k === 'close' && stack.length > 1) {{
                stack.pop();
              }}
            }}
          }} else {{
            entry.el.textContent = stripToPlain(text);
          }}
          entry.applied = true;
        }}
      }}
    }}

    function pushSegment(seg, entry) {{
      const len = seg.text.length;
      totalCandidates++;
      if (entries.size >= MAX_SEGMENTS || totalChars + len > MAX_TOTAL_CHARS) {{
        skippedCount++;
        return false;
      }}
      const id = nextId++;
      seg.id = id;
      entry.id = id;
      entry.applied = false;
      entry.lastText = null;
      entry.lastIsHtml = false;
      entry.transEl = null;
      entries.set(id, entry);
      totalChars += len;
      return true;
    }}

    function collect(root, out, isIncremental) {{
      if (!isIncremental && titleEntryId === null && document.title && isTranslatable(document.title)) {{
        const seg = {{ id: 0, text: document.title.trim(), isHtml: false, tier: 0 }};
        if (pushSegment(seg, {{ kind: 'title', orig: document.title }})) {{
          titleEntryId = seg.id;
          out.push(seg);
        }}
      }}

      function visit(node) {{
        if (!node) return;
        if (node.nodeType === 11) {{
          for (const ch of node.childNodes) visit(ch);
          return;
        }}
        if (node.nodeType === 3) {{
          if (seenNodes.has(node)) return;
          const orig = node.nodeValue || '';
          const trimmed = orig.trim();
          if (!isTranslatable(trimmed)) return;
          seenNodes.add(node);
          const seg = {{ id: 0, text: trimmed, isHtml: false, tier: getTier(node.parentElement, false) }};
          if (pushSegment(seg, {{ kind: 'text', node, orig }})) out.push(seg);
          return;
        }}
        if (node.nodeType !== 1) return;
        const el = node;
        if (shouldSkipEl(el)) {{
          // Still inspect translatable attributes on inputs/buttons that are visible
          if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') {{
            const ph = el.getAttribute('placeholder');
            if (ph && isTranslatable(ph) && markAttrSeen(el, 'placeholder')) {{
              const seg = {{ id: 0, text: ph.trim(), isHtml: false, tier: getTier(el, false) }};
              if (pushSegment(seg, {{ kind: 'attr', el, attrName: 'placeholder', orig: ph }})) out.push(seg);
            }}
            const ty = (el.getAttribute('type') || '').toLowerCase();
            if (el.tagName === 'INPUT' && (ty === 'button' || ty === 'submit' || ty === 'reset')) {{
              const val = el.getAttribute('value');
              if (val && isTranslatable(val) && markAttrSeen(el, 'value')) {{
                const seg = {{ id: 0, text: val.trim(), isHtml: false, tier: getTier(el, false) }};
                if (pushSegment(seg, {{ kind: 'attr', el, attrName: 'value', orig: val }})) out.push(seg);
              }}
            }}
          }}
          return;
        }}
        for (const attr of ATTR_NAMES) {{
          const v = el.getAttribute(attr);
          if (v && isTranslatable(v) && markAttrSeen(el, attr)) {{
            const seg = {{ id: 0, text: v.trim(), isHtml: false, tier: getTier(el, false) }};
            if (pushSegment(seg, {{ kind: 'attr', el, attrName: attr, orig: v }})) out.push(seg);
          }}
        }}
        if (BLOCK_TAGS.has(el.tagName)) {{
          const info = canSerializeInlineBlock(el);
          if (info) {{
            const snap = snapshotInlineBlock(el);
            const seg = {{ id: 0, text: snap.html, isHtml: true, tier: getTier(el, false) }};
            if (pushSegment(seg, {{
              kind: 'html',
              el,
              inlineMap: snap.inlineMap,
              inlineOrigChildren: snap.inlineOrigChildren,
              origNodes: snap.origNodes,
              origTextValues: snap.origTextValues,
            }})) {{
              out.push(seg);
              return;
            }}
          }}
        }}
        if (el.shadowRoot) visit(el.shadowRoot);
        for (const ch of el.childNodes) visit(ch);
      }}

      visit(root);
    }}

    return {{
      extract(isIncremental) {{
        const segments = [];
        skippedCount = 0;
        totalCandidates = 0;
        const root = document.body || document.documentElement;
        if (root) collect(root, segments, isIncremental);
        segments.sort((a, b) => a.tier - b.tier || a.id - b.id);
        return {{
          segments,
          skippedCount,
          totalCandidates,
          pageLang: (document.documentElement && document.documentElement.lang) ? document.documentElement.lang : null,
          docUrl: location.href,
          controllerReady: true,
        }};
      }},
      applyChunk(items, mode) {{
        currentMode = mode || currentMode;
        for (const item of items) {{
          const entry = entries.get(item.id);
          if (!entry || !item.text) continue;
          applyEntry(entry, item.text, !!item.isHtml, currentMode);
        }}
      }},
      setMode(mode) {{
        currentMode = mode || 'replace';
        if (currentMode !== 'bilingual') removeStyle();
        for (const entry of entries.values()) {{
          if (entry.lastText !== null) applyEntry(entry, entry.lastText, entry.lastIsHtml, currentMode);
        }}
      }},
      restore() {{
        removeStyle();
        for (const entry of entries.values()) restoreEntry(entry);
        entries.clear();
        try {{ delete document[STORE_KEY]; }} catch (_) {{}}
      }},
    }};
  }}

  let slot = document[STORE_KEY];
  if (!slot) {{
    const CTRL_SYM = Symbol('aetherTranslateController');
    const box = Object.create(null);
    box[CTRL_SYM] = createController();
    slot = Object.freeze({{
      extract: (inc) => (box[CTRL_SYM] ? box[CTRL_SYM].extract(inc) : null),
      applyChunk: (items, m) => {{ if (box[CTRL_SYM]) box[CTRL_SYM].applyChunk(items, m); }},
      setMode: (m) => {{ if (box[CTRL_SYM]) box[CTRL_SYM].setMode(m); }},
      restore: () => {{
        const c = box[CTRL_SYM];
        delete box[CTRL_SYM];
        if (c) c.restore();
      }},
    }});
    Object.defineProperty(document, STORE_KEY, {{
      value: slot,
      enumerable: false,
      writable: false,
      configurable: true,
    }});
  }}
  return slot.extract({inc_literal});
}})()"#
    )
}

/// Builds the incremental chunk-application script referencing the CSPRNG-keyed controller.
pub(crate) fn build_apply_chunk_script(
    secret: &str,
    items: &[PageTranslateApplyItem],
    mode: TranslateRenderMode,
) -> String {
    let secret_json = serde_json::to_string(secret).unwrap_or_else(|_| "\"\"".into());
    let items_json = serde_json::to_string(items).unwrap_or_else(|_| "[]".into());
    let mode_json = serde_json::to_string(mode.as_str()).unwrap_or_else(|_| "\"replace\"".into());
    format!(
        "(() => {{ const c = document['_' + {secret_json}]; if (c) c.applyChunk({items_json}, {mode_json}); }})()"
    )
}

/// Builds the instant mode-toggle script (`replace` ↔ `bilingual`) with zero network calls.
pub(crate) fn build_set_mode_script(secret: &str, mode: TranslateRenderMode) -> String {
    let secret_json = serde_json::to_string(secret).unwrap_or_else(|_| "\"\"".into());
    let mode_json = serde_json::to_string(mode.as_str()).unwrap_or_else(|_| "\"replace\"".into());
    format!(
        "(() => {{ const c = document['_' + {secret_json}]; if (c) c.setMode({mode_json}); }})()"
    )
}

/// Builds the complete restore script reverting DOM text, inline nodes, attributes, `<title>`, and bilingual spans.
pub(crate) fn build_restore_script(secret: &str) -> String {
    let secret_json = serde_json::to_string(secret).unwrap_or_else(|_| "\"\"".into());
    format!("(() => {{ const c = document['_' + {secret_json}]; if (c) c.restore(); }})()")
}

/// Runs the progressive XSS-safe DOM translation extractor asynchronously on the UI STA thread.
#[allow(clippy::too_many_arguments)]
pub fn extract_page_segments_async<W: AsWebViewRef + ?Sized>(
    webview: &W,
    tab_id: String,
    job_id: String,
    nav_epoch: u64,
    secret: String,
    mode: TranslateRenderMode,
    incremental: bool,
    proxy: EventLoopProxy<UserEvent>,
) {
    let script = build_extract_segments_script(&secret, mode, incremental);
    // SAFETY: Executes the page-translation extractor script on a live `ICoreWebView2` on the UI STA thread.
    unsafe {
        let Some(core) = webview.wv_core() else {
            let _ = proxy.send_event(UserEvent::PageTranslateExtracted {
                tab_id,
                job_id,
                nav_epoch,
                payload: Err("WebView2 CoreWebView2 unavailable".to_string()),
            });
            return;
        };
        let script_h = HSTRING::from(script);
        let err_tab = tab_id.clone();
        let err_job = job_id.clone();
        let err_proxy = proxy.clone();
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |hr, raw| {
            if hr.is_err() {
                let _ = proxy.send_event(UserEvent::PageTranslateExtracted {
                    tab_id,
                    job_id,
                    nav_epoch,
                    payload: Err(format!("Page extraction script failed (hr={hr:?})")),
                });
                return Ok(());
            }
            let payload = parse_extract_result_json(&raw);
            let _ = proxy.send_event(UserEvent::PageTranslateExtracted {
                tab_id,
                job_id,
                nav_epoch,
                payload,
            });
            Ok(())
        }));
        if core.ExecuteScript(&script_h, &handler).is_err() {
            let _ = err_proxy.send_event(UserEvent::PageTranslateExtracted {
                tab_id: err_tab,
                job_id: err_job,
                nav_epoch,
                payload: Err("ExecuteScript COM call failed".to_string()),
            });
        }
    }
}

/// Applies one completed chunk of translated segments incrementally to the live DOM.
pub fn apply_translated_chunk<W: AsWebViewRef + ?Sized>(
    webview: &W,
    secret: &str,
    items: &[PageTranslateApplyItem],
    mode: TranslateRenderMode,
) {
    if items.is_empty() || secret.is_empty() {
        return;
    }
    let script = build_apply_chunk_script(secret, items, mode);
    let _ = webview.wv_eval(&script);
}

/// Toggles between `replace` and `bilingual` rendering on already-translated segments.
pub fn set_page_translate_mode<W: AsWebViewRef + ?Sized>(
    webview: &W,
    secret: &str,
    mode: TranslateRenderMode,
) {
    if secret.is_empty() {
        return;
    }
    let script = build_set_mode_script(secret, mode);
    let _ = webview.wv_eval(&script);
}

/// Restores all original page text, inline nodes, attributes, `<title>`, and removes bilingual spans.
pub fn restore_page_translation<W: AsWebViewRef + ?Sized>(webview: &W, secret: &str) {
    if secret.is_empty() {
        return;
    }
    let script = build_restore_script(secret);
    let _ = webview.wv_eval(&script);
}

/// Returns the DOM text extraction script used by AI chat/summarize and Aether Work.
/// Works identically on foreground and hidden/background WebViews: skips `display:none` /
/// `visibility:hidden` subtrees (e.g. collapsed mega-menus), skips semantic chrome and
/// checkbox filter sidebars, prefers primary content containers (`main`, `article`,
/// `#content`, `#main`), preserves prices & numeric specs, dedupes consecutive strings,
/// and caps extraction at 1,200 nodes / 24,000 characters.
pub(crate) fn build_ai_extract_dom_text_script() -> &'static str {
    r#"(() => {
  const SKIP = new Set(['SCRIPT','STYLE','NOSCRIPT','CODE','PRE','TEXTAREA','INPUT','SELECT','OPTION','SVG','MATH','KBD','HEADER','NAV','FOOTER','ASIDE']);
  const SKIP_SELECTOR = 'script,style,noscript,code,pre,textarea,input,select,option,svg,math,kbd,header,nav,footer,aside,[role="navigation"],[role="banner"],[role="contentinfo"],[role="complementary"],[aria-hidden="true"],[contenteditable=""],[contenteditable="true"],[contenteditable="plaintext-only"]';
  const MAX_NODES = 1200;
  const MAX_TOTAL_CHARS = 24000;
  const hiddenCache = new WeakMap();
  const filterContainers = new WeakSet();
  for (const el of document.querySelectorAll('form, aside, [class*="filter" i], [id*="filter" i]')) {
    if (el.querySelector('h1, article')) continue;
    const checks = el.querySelectorAll('input[type="checkbox"], input[type="radio"]').length;
    if (checks >= 5 && (el.textContent || '').length < 12000) {
      filterContainers.add(el);
    }
  }
  const isHiddenOrFilter = (el, stopAt) => {
    let cur = el;
    const chain = [];
    let blocked = false;
    while (cur && cur !== stopAt && cur.nodeType === 1) {
      if (filterContainers.has(cur)) {
        blocked = true;
        break;
      }
      if (hiddenCache.has(cur)) {
        blocked = hiddenCache.get(cur);
        break;
      }
      chain.push(cur);
      if (cur.hidden || cur.getAttribute('aria-hidden') === 'true') {
        blocked = true;
        break;
      }
      const style = window.getComputedStyle ? window.getComputedStyle(cur) : null;
      if (style && (style.display === 'none' || style.visibility === 'hidden')) {
        blocked = true;
        break;
      }
      cur = cur.parentElement;
    }
    for (let i = 0; i < chain.length; i++) {
      hiddenCache.set(chain[i], blocked);
    }
    return blocked;
  };
  const extractFrom = (root) => {
    const texts = [];
    let totalChars = 0;
    let last = '';
    if (!root) return texts;
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    let n;
    while ((n = walker.nextNode()) && texts.length < MAX_NODES && totalChars < MAX_TOTAL_CHARS) {
      const parent = n.parentElement;
      if (!parent || SKIP.has(parent.tagName) || parent.isContentEditable) continue;
      if (parent.closest && parent.closest(SKIP_SELECTOR)) continue;
      if (isHiddenOrFilter(parent, root)) continue;
      const trimmed = (n.nodeValue || '').trim();
      if (trimmed.length < 2 || !/[\p{L}\d]/u.test(trimmed)) continue;
      if (trimmed === last) continue;
      last = trimmed;
      texts.push(trimmed);
      totalChars += trimmed.length + 1;
    }
    return texts;
  };
  const primary = document.querySelector('main, [role="main"], article, #content, #main');
  if (primary) {
    const primaryTexts = extractFrom(primary);
    if (primaryTexts.length >= 40) return primaryTexts;
  }
  return extractFrom(document.body || document.documentElement);
})()"#
}

/// Lightweight text extractor kept exclusively for AI summarization (`__aether_ai__:`).
/// Non-AI legacy page extraction fails closed — full-page translation uses `extract_page_segments_async`.
pub fn extract_translatable_nodes_async<W: AsWebViewRef + ?Sized>(
    webview: &W,
    tab_id: String,
    target_lang: String,
    ipc_id: String,
    proxy: EventLoopProxy<UserEvent>,
) {
    if !ipc_id.starts_with("__aether_ai__:") {
        let _ = proxy.send_event(UserEvent::TranslateDomExtractFailed { tab_id, ipc_id });
        return;
    }
    let script = build_ai_extract_dom_text_script();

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
            let Ok(texts) = serde_json::from_str::<Vec<String>>(&raw) else {
                let _ = proxy.send_event(UserEvent::TranslateDomExtractFailed { tab_id, ipc_id });
                return Ok(());
            };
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

/// Builds the Aether Work DOM extraction script returning `{ texts, links }`.
/// Reuses the hidden/filter-sidebar exclusions and primary container targeting from
/// [`build_ai_extract_dom_text_script`], while capturing verified `http(s)` anchor hrefs
/// out-of-band with compact `[L#]` markers at link boundaries (and single-link card fallback
/// for stretched-link product cards).
pub(crate) fn build_work_extract_dom_script() -> &'static str {
    r#"(() => {
  const SKIP = new Set(['SCRIPT','STYLE','NOSCRIPT','CODE','PRE','TEXTAREA','INPUT','SELECT','OPTION','SVG','MATH','KBD','HEADER','NAV','FOOTER','ASIDE']);
  const SKIP_SELECTOR = 'script,style,noscript,code,pre,textarea,input,select,option,svg,math,kbd,header,nav,footer,aside,[role="navigation"],[role="banner"],[role="contentinfo"],[role="complementary"],[aria-hidden="true"],[contenteditable=""],[contenteditable="true"],[contenteditable="plaintext-only"]';
  const CARD_SELECTOR = 'article,li,[class*="card" i],[class*="product" i],[data-id],[data-product-id]';
  const MAX_NODES = 1200;
  const MAX_TOTAL_CHARS = 24000;
  const MAX_LINKS = 200;
  const MAX_LABEL_CHARS = 220;
  const hiddenCache = new WeakMap();
  const cardHrefCache = new WeakMap();
  const filterContainers = new WeakSet();
  for (const el of document.querySelectorAll('form, aside, [class*="filter" i], [id*="filter" i]')) {
    if (el.querySelector('h1, article')) continue;
    const checks = el.querySelectorAll('input[type="checkbox"], input[type="radio"]').length;
    if (checks >= 5 && (el.textContent || '').length < 12000) {
      filterContainers.add(el);
    }
  }
  const normalizePageUrl = (raw) => {
    try {
      const u = new URL(raw);
      if ((u.protocol !== 'http:' && u.protocol !== 'https:') || !u.host) return '';
      if (u.hash && !u.hash.startsWith('#/') && !u.hash.startsWith('#!')) u.hash = '';
      return u.href;
    } catch (_) {
      return '';
    }
  };
  const pageUrl = normalizePageUrl(location.href);
  const normalizeHref = (raw) => {
    if (!raw) return null;
    const trimmed = String(raw).trim();
    if (!trimmed || trimmed === '#') return null;
    try {
      const u = new URL(trimmed, location.href);
      if ((u.protocol !== 'http:' && u.protocol !== 'https:') || !u.host) return null;
      if (u.hash && !u.hash.startsWith('#/') && !u.hash.startsWith('#!')) u.hash = '';
      const href = u.href;
      if (href.length > 1024) return null;
      if (pageUrl && href === pageUrl) return null;
      return href;
    } catch (_) {
      return null;
    }
  };
  const isHiddenOrFilter = (el, stopAt) => {
    let cur = el;
    const chain = [];
    let blocked = false;
    while (cur && cur !== stopAt && cur.nodeType === 1) {
      if (filterContainers.has(cur)) {
        blocked = true;
        break;
      }
      if (hiddenCache.has(cur)) {
        blocked = hiddenCache.get(cur);
        break;
      }
      chain.push(cur);
      if (cur.hidden || cur.getAttribute('aria-hidden') === 'true') {
        blocked = true;
        break;
      }
      const style = window.getComputedStyle ? window.getComputedStyle(cur) : null;
      if (style && (style.display === 'none' || style.visibility === 'hidden')) {
        blocked = true;
        break;
      }
      cur = cur.parentElement;
    }
    for (let i = 0; i < chain.length; i++) {
      hiddenCache.set(chain[i], blocked);
    }
    return blocked;
  };
  const findCardFallbackHref = (parent, root) => {
    if (!parent || !parent.closest) return null;
    const card = parent.closest(CARD_SELECTOR);
    if (!card || card === root || (root && root.contains && !root.contains(card))) return null;
    if ((card.textContent || '').length > 1500) return null;
    if (cardHrefCache.has(card)) return cardHrefCache.get(card);
    const unique = new Set();
    const anchors = card.querySelectorAll('a[href]');
    for (let i = 0; i < anchors.length; i++) {
      const a = anchors[i];
      if (isHiddenOrFilter(a, card)) continue;
      const href = normalizeHref(a.getAttribute('href'));
      if (!href) continue;
      unique.add(href);
      if (unique.size > 1) break;
    }
    const found = unique.size === 1 ? unique.values().next().value : null;
    cardHrefCache.set(card, found);
    return found;
  };
  const extractFrom = (root) => {
    const texts = [];
    const links = [];
    const hrefToId = new Map();
    const hrefToLink = new Map();
    let totalChars = 0;
    let last = '';
    let lastHref = '';
    if (!root) return { texts, links };
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    let n;
    while ((n = walker.nextNode()) && texts.length < MAX_NODES && totalChars < MAX_TOTAL_CHARS) {
      const parent = n.parentElement;
      if (!parent || SKIP.has(parent.tagName) || parent.isContentEditable) continue;
      if (parent.closest && parent.closest(SKIP_SELECTOR)) continue;
      if (isHiddenOrFilter(parent, root)) continue;
      const trimmed = (n.nodeValue || '').trim();
      if (trimmed.length < 2 || !/[\p{L}\d]/u.test(trimmed)) continue;
      const anchor = parent.closest ? parent.closest('a[href]') : null;
      const href = anchor ? normalizeHref(anchor.getAttribute('href')) : findCardFallbackHref(parent, root);
      const hrefKey = href || '';
      if (trimmed === last && hrefKey === lastHref) continue;
      last = trimmed;
      let outText = trimmed;
      if (href) {
        let id = hrefToId.get(href);
        let linkObj = hrefToLink.get(href);
        if (!id && links.length < MAX_LINKS) {
          id = 'L' + (links.length + 1);
          linkObj = { id, url: href, label: '' };
          hrefToId.set(href, id);
          hrefToLink.set(href, linkObj);
          links.push(linkObj);
        }
        if (id && linkObj) {
          if (linkObj.label.length < MAX_LABEL_CHARS) {
            const nextLabel = linkObj.label ? (linkObj.label + ' ' + trimmed) : trimmed;
            linkObj.label = nextLabel.slice(0, MAX_LABEL_CHARS);
          }
          if (href !== lastHref) {
            outText = '[' + id + '] ' + trimmed;
          }
          lastHref = href;
        } else {
          lastHref = '';
        }
      } else {
        lastHref = '';
      }
      texts.push(outText);
      totalChars += outText.length + 1;
    }
    return { texts, links };
  };
  const primary = document.querySelector('main, [role="main"], article, #content, #main');
  if (primary) {
    const primaryRes = extractFrom(primary);
    if (primaryRes.texts.length >= 40) return primaryRes;
  }
  return extractFrom(document.body || document.documentElement);
})()"#
}

/// Parses the JSON object returned by [`build_work_extract_dom_script`] into `(texts, links)`.
pub(crate) fn parse_work_extract_payload(
    raw: &str,
) -> Option<(Vec<String>, Vec<WorkExtractedLink>)> {
    #[derive(serde::Deserialize)]
    struct RawWorkPayload {
        #[serde(default)]
        texts: Vec<String>,
        #[serde(default)]
        links: Vec<WorkExtractedLink>,
    }

    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "null" || trimmed == "undefined" {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    if !val.is_object() {
        return None;
    }
    let parsed: RawWorkPayload = serde_json::from_value(val).ok()?;
    Some((parsed.texts, parsed.links))
}

/// Extracts visible text lines and verified `http(s)` links for Aether Work expeditions.
/// Fails closed unless `request_id` carries the `__aether_ai__:__aether_work__:` gate prefix.
pub fn extract_work_dom_async<W: AsWebViewRef + ?Sized>(
    webview: &W,
    tab_id: String,
    request_id: String,
    proxy: EventLoopProxy<UserEvent>,
) {
    if !request_id.starts_with("__aether_ai__:__aether_work__:") {
        let _ = proxy.send_event(UserEvent::WorkTabDomExtracted {
            tab_id,
            request_id,
            texts: Vec::new(),
            links: Vec::new(),
        });
        return;
    }
    let script = build_work_extract_dom_script();

    // SAFETY: Executes Aether Work DOM text+link extraction on a live `ICoreWebView2` on the UI STA thread.
    unsafe {
        let Some(core) = webview.wv_core() else {
            let _ = proxy.send_event(UserEvent::WorkTabDomExtracted {
                tab_id,
                request_id,
                texts: Vec::new(),
                links: Vec::new(),
            });
            return;
        };
        let script_h = HSTRING::from(script);
        let err_tab_id = tab_id.clone();
        let err_req_id = request_id.clone();
        let err_proxy = proxy.clone();
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |hr, raw| {
            let (texts, links) = if hr.is_ok() {
                parse_work_extract_payload(&raw).unwrap_or_default()
            } else {
                (Vec::new(), Vec::new())
            };
            let _ = proxy.send_event(UserEvent::WorkTabDomExtracted {
                tab_id,
                request_id,
                texts,
                links,
            });
            Ok(())
        }));
        if core.ExecuteScript(&script_h, &handler).is_err() {
            let _ = err_proxy.send_event(UserEvent::WorkTabDomExtracted {
                tab_id: err_tab_id,
                request_id: err_req_id,
                texts: Vec::new(),
                links: Vec::new(),
            });
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_extract_result_json_rejects_null_and_invalid_and_parses_segments() {
        assert!(parse_extract_result_json("null").is_err());
        assert!(parse_extract_result_json("undefined").is_err());
        assert!(parse_extract_result_json("").is_err());
        assert!(parse_extract_result_json("[]").is_err());
        assert!(parse_extract_result_json("{not json").is_err());

        let ok = parse_extract_result_json(
            r#"{"segments":[{"id":1,"text":"Hello","isHtml":false,"tier":0}],"skippedCount":2,"totalCandidates":3,"pageLang":"en","docUrl":"https://example.com","controllerReady":true}"#,
        )
        .expect("valid extractor json");
        assert_eq!(ok.segments.len(), 1);
        assert_eq!(ok.segments[0].text, "Hello");
        assert_eq!(ok.skipped_count, 2);
        assert_eq!(ok.page_lang.as_deref(), Some("en"));
        assert_eq!(ok.doc_url, "https://example.com");
    }

    #[test]
    fn generated_translate_scripts_have_zero_xss_sinks_and_no_window_globals() {
        let extract =
            build_extract_segments_script("secret123", TranslateRenderMode::Bilingual, false);
        let apply = build_apply_chunk_script(
            "secret123",
            &[PageTranslateApplyItem {
                id: 1,
                text: "<img src=x onerror=alert(1)>".to_string(),
                is_html: true,
            }],
            TranslateRenderMode::Bilingual,
        );
        let mode = build_set_mode_script("secret123", TranslateRenderMode::Replace);
        let restore = build_restore_script("secret123");

        for script in [&extract, &apply, &mode, &restore] {
            assert!(!script.contains("innerHTML"));
            assert!(!script.contains("outerHTML"));
            assert!(!script.contains("insertAdjacentHTML"));
            assert!(!script.contains("document.write"));
            assert!(!script.contains("DOMParser"));
            assert!(!script.contains("window.__aether"));
            assert!(!script.contains("Symbol.for"));
        }
        assert!(extract.contains("Symbol('aetherTranslateController')"));
        assert!(extract.contains("Object.defineProperty(document, STORE_KEY"));
        assert!(extract.contains("Object.freeze("));
        assert!(apply.contains("document['_' + \"secret123\"]"));
        assert!(apply.contains("\\u003c") || apply.contains("<img src=x onerror=alert(1)>"));
        // Even if payload contains quotes/tags, it is JSON-stringified as data, never interpolated as code.
        let evil = build_apply_chunk_script(
            "secret123",
            &[PageTranslateApplyItem {
                id: 2,
                text: "\");alert(1);//".to_string(),
                is_html: false,
            }],
            TranslateRenderMode::Replace,
        );
        assert!(evil.contains("\\\");alert(1);//"));
        assert!(extract.contains("shadowRoot"));
        assert!(extract.contains("notranslate"));
    }

    #[test]
    fn ai_dom_extract_script_targets_main_skips_chrome_and_keeps_prices() {
        let script = build_ai_extract_dom_text_script();
        assert!(script.contains(r#"main, [role="main"], article, #content, #main"#));
        assert!(script.contains("primaryTexts.length >= 40"));
        assert!(script.contains("header,nav,footer,aside"));
        assert!(script.contains(r#"[role="navigation"]"#));
        assert!(script.contains(r#"[role="banner"]"#));
        assert!(script.contains(r#"[role="contentinfo"]"#));
        assert!(script.contains(r#"[role="complementary"]"#));
        assert!(script.contains(r#"[aria-hidden="true"]"#));
        assert!(script.contains("WeakMap"));
        assert!(script.contains("WeakSet"));
        assert!(script.contains("style.display === 'none'"));
        assert!(script.contains("style.visibility === 'hidden'"));
        assert!(script.contains(r#"input[type="checkbox"], input[type="radio"]"#));
        assert!(script.contains("if (trimmed === last) continue;"));
        assert!(script.contains(r"!/[\p{L}\d]/u.test(trimmed)"));
        assert!(!script.contains(r"/^[\d\s\p{P}\p{S}]+$/u"));
        assert!(script.contains("MAX_NODES = 1200"));
        assert!(script.contains("MAX_TOTAL_CHARS = 24000"));
    }

    #[test]
    fn work_dom_extract_script_enforces_http_allowlist_card_fallback_and_has_no_xss_sinks() {
        let script = build_work_extract_dom_script();
        assert!(!script.contains("innerHTML"));
        assert!(!script.contains("outerHTML"));
        assert!(!script.contains("insertAdjacentHTML"));
        assert!(!script.contains("document.write"));
        assert!(!script.contains("DOMParser"));
        assert!(!script.contains("window.__aether"));
        assert!(script.contains("MAX_LINKS = 200"));
        assert!(script.contains("u.protocol !== 'http:' && u.protocol !== 'https:'"));
        assert!(script.contains("!u.hash.startsWith('#/') && !u.hash.startsWith('#!')"));
        assert!(script.contains("findCardFallbackHref"));
        assert!(script.contains("cardHrefCache"));
        assert!(script.contains("unique.size === 1"));
        assert!(script.contains("return { texts, links }"));
    }

    #[test]
    fn parse_work_extract_payload_handles_valid_and_rejects_malformed_json() {
        assert!(parse_work_extract_payload("null").is_none());
        assert!(parse_work_extract_payload("undefined").is_none());
        assert!(parse_work_extract_payload("").is_none());
        assert!(parse_work_extract_payload("[]").is_none());
        assert!(parse_work_extract_payload("{bad").is_none());

        let (texts, links) = parse_work_extract_payload(
            r#"{"texts":["[L1] Bebek Tulumu","149,80 TL"],"links":[{"id":"L1","url":"https://www.trendyol.com/p-1","label":"Bebek Tulumu 149,80 TL"}]}"#,
        )
        .expect("valid work payload");
        assert_eq!(texts, vec!["[L1] Bebek Tulumu", "149,80 TL"]);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].id, "L1");
        assert_eq!(links[0].url, "https://www.trendyol.com/p-1");
        assert_eq!(links[0].label, "Bebek Tulumu 149,80 TL");
    }
}
