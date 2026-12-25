(() => {
  const STORE_KEY = '_' + "__AETHER_TRANSLATE_SECRET_JSON__";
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
  const LETTERS_2_RE = /\p{L}.*\p{L}/u;
  const URL_RE = /^(?:https?:\/\/|www\.)\S+$/i;
  const EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
  const ATTR_NAMES = ['placeholder', 'alt', 'aria-label', 'title'];
  const STYLE_ATTR = 'data-aether-trans-style';
  const TRANS_ATTR = 'data-aether-trans';

  function isTranslatable(raw) {
    const s = (raw || '').trim();
    if (!s) return false;
    if (URL_RE.test(s) || EMAIL_RE.test(s)) return false;
    return CJK_RE.test(s) || LETTERS_2_RE.test(s);
  }

  function escText(s) {
    return s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  }

  function decodeEntities(raw) {
    return raw.replace(/&(#x[0-9a-fA-F]+|#[0-9]+|amp|lt|gt|quot|apos|nbsp);/g, (_, e) => {
      if (e === 'amp') return '&';
      if (e === 'lt') return '<';
      if (e === 'gt') return '>';
      if (e === 'quot') return '"';
      if (e === 'apos') return "'";
      if (e === 'nbsp') return '\u00a0';
      if (e[0] === '#') {
        const cp = e[1] === 'x' || e[1] === 'X' ? parseInt(e.slice(2), 16) : parseInt(e.slice(1), 10);
        if (Number.isFinite(cp) && cp > 0 && cp <= 0x10ffff) {
          try { return String.fromCodePoint(cp); } catch (_) { return ''; }
        }
      }
      return '';
    });
  }

  function parseSafeTokens(html, maxIdx) {
    const tokens = [];
    const stack = [];
    const used = new Set();
    let i = 0;
    const len = html.length;
    while (i < len) {
      const lt = html.indexOf('<', i);
      if (lt === -1) {
        tokens.push({ k: 'text', v: decodeEntities(html.slice(i)) });
        break;
      }
      if (lt > i) {
        tokens.push({ k: 'text', v: decodeEntities(html.slice(i, lt)) });
      }
      const gt = html.indexOf('>', lt + 1);
      if (gt === -1) return null;
      const inner = html.slice(lt + 1, gt).trim();
      i = gt + 1;
      if (!inner) return null;
      if (inner[0] === '/') {
        const tag = inner.slice(1).trim().toLowerCase();
        if (!INLINE_LOWER.has(tag)) return null;
        if (!stack.length || stack[stack.length - 1] !== tag) return null;
        stack.pop();
        tokens.push({ k: 'close', tag });
      } else {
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
        tokens.push({ k: 'open', tag, idx });
        if (selfClose) {
          tokens.push({ k: 'close', tag });
        } else {
          stack.push(tag);
        }
      }
    }
    if (stack.length !== 0 || used.size !== maxIdx) return null;
    return tokens;
  }

  function stripToPlain(html) {
    let out = '';
    let i = 0;
    while (i < html.length) {
      const lt = html.indexOf('<', i);
      if (lt === -1) { out += html.slice(i); break; }
      out += html.slice(i, lt);
      const gt = html.indexOf('>', lt + 1);
      if (gt === -1) { out += html.slice(lt); break; }
      i = gt + 1;
    }
    return decodeEntities(out).trim();
  }

  function safeHttpHref(el) {
    if (!el || el.tagName !== 'A') return null;
    const raw = el.getAttribute('href');
    if (!raw) return null;
    try {
      const u = new URL(raw, location.href);
      return (u.protocol === 'http:' || u.protocol === 'https:') ? u.href : null;
    } catch (_) {
      return null;
    }
  }

  function shouldSkipEl(el) {
    if (!el || el.nodeType !== 1) return true;
    if (SKIP_TAGS.has(el.tagName)) return true;
    if (el.hidden || el.getAttribute(TRANS_ATTR) === '1') return true;
    const trAttr = el.getAttribute('translate');
    if (trAttr && trAttr.toLowerCase() === 'no') return true;
    if (el.classList && el.classList.contains('notranslate')) return true;
    if (el.getAttribute('aria-hidden') === 'true') return true;
    const ce = el.getAttribute('contenteditable');
    if (ce === '' || ce === 'true' || ce === 'plaintext-only') return true;
    try {
      const cs = getComputedStyle(el);
      if (cs.display === 'none' || cs.visibility === 'hidden') return true;
    } catch (_) {}
    return false;
  }

  function ensureStyle() {
    if (document.querySelector('style[' + STYLE_ATTR + '="1"]')) return;
    const st = document.createElement('style');
    st.setAttribute(STYLE_ATTR, '1');
    st.textContent =
      'span[data-aether-trans="1"].aether-tr-block{display:block;margin-top:0.28em;padding-inline-start:0.55em;border-inline-start:2px solid rgba(99,102,241,0.55);font-size:0.95em;line-height:1.45;opacity:0.94;}' +
      'span[data-aether-trans="1"].aether-tr-inline{display:inline;margin-inline-start:0.35em;padding-inline-start:0.35em;border-inline-start:2px solid rgba(99,102,241,0.45);font-size:0.93em;opacity:0.92;}' +
      'span[data-aether-trans="1"] a{text-decoration:underline;color:inherit;}';
    (document.head || document.documentElement).appendChild(st);
  }

  function removeStyle() {
    document.querySelectorAll('style[' + STYLE_ATTR + '="1"]').forEach(el => el.remove());
  }

  function getTier(el, isTitle) {
    if (isTitle) return 0;
    const vh = window.innerHeight || 900;
    if (!el || !el.getBoundingClientRect) return 2;
    const r = el.getBoundingClientRect();
    if (r.width === 0 && r.height === 0) return 2;
    if (r.bottom >= -50 && r.top <= vh + 50) return 0;
    if (r.bottom >= -vh * 1.5 && r.top <= vh * 2.5) return 1;
    return 2;
  }

  function createController() {
    const entries = new Map();
    const seenNodes = new WeakSet();
    const seenBlocks = new WeakSet();
    const seenAttrs = new WeakMap();
    let nextId = 1;
    let totalChars = 0;
    let skippedCount = 0;
    let totalCandidates = 0;
    let titleEntryId = null;
    let currentMode = "__AETHER_TRANSLATE_MODE_JSON__";

    function markAttrSeen(el, name) {
      let set = seenAttrs.get(el);
      if (!set) { set = new Set(); seenAttrs.set(el, set); }
      if (set.has(name)) return false;
      set.add(name);
      return true;
    }

    function canSerializeInlineBlock(el) {
      if (seenBlocks.has(el)) return null;
      let inlineCount = 0;
      let textLen = 0;
      function inspect(node, depth) {
        if (depth > 3) return false;
        for (const ch of node.childNodes) {
          if (ch.nodeType === 3) {
            textLen += (ch.nodeValue || '').length;
            if (textLen > 900) return false;
          } else if (ch.nodeType === 1) {
            if (!INLINE_TAGS.has(ch.tagName) || shouldSkipEl(ch)) return false;
            inlineCount++;
            if (inlineCount > 12) return false;
            if (!inspect(ch, depth + 1)) return false;
          }
        }
        return true;
      }
      if (!inspect(el, 0)) return null;
      if (inlineCount === 0) return null;
      const fullText = (el.textContent || '').trim();
      if (!isTranslatable(fullText)) return null;
      return { fullText, textLen };
    }

    function snapshotInlineBlock(el) {
      const inlineMap = [];
      const inlineOrigChildren = [];
      const origNodes = Array.from(el.childNodes);
      const origTextValues = new Map();
      function serialize(node) {
        let out = '';
        for (const ch of node.childNodes) {
          if (ch.nodeType === 3) {
            const nv = ch.nodeValue || '';
            origTextValues.set(ch, nv);
            seenNodes.add(ch);
            out += escText(nv);
          } else if (ch.nodeType === 1 && INLINE_TAGS.has(ch.tagName)) {
            const idx = inlineMap.length;
            const tag = ch.tagName.toLowerCase();
            inlineMap.push(ch);
            inlineOrigChildren.push(Array.from(ch.childNodes));
            out += '<' + tag + ' data-i="' + idx + '">' + serialize(ch) + '</' + tag + '>';
          }
        }
        return out;
      }
      const html = serialize(el).trim();
      seenBlocks.add(el);
      return { html, inlineMap, inlineOrigChildren, origNodes, origTextValues };
    }

    function restoreEntry(entry) {
      if (entry.transEl && entry.transEl.parentNode) {
        entry.transEl.remove();
      }
      entry.transEl = null;
      if (entry.kind === 'title') {
        document.title = entry.orig;
      } else if (entry.kind === 'attr') {
        if (entry.el && entry.el.isConnected) entry.el.setAttribute(entry.attrName, entry.orig);
      } else if (entry.kind === 'text') {
        if (entry.node) entry.node.nodeValue = entry.orig;
      } else if (entry.kind === 'html') {
        if (entry.el) {
          for (const [tn, val] of entry.origTextValues.entries()) {
            tn.nodeValue = val;
          }
          for (let k = 0; k < entry.inlineMap.length; k++) {
            const childEl = entry.inlineMap[k];
            while (childEl.firstChild) childEl.removeChild(childEl.firstChild);
            for (const c of entry.inlineOrigChildren[k]) childEl.appendChild(c);
          }
          while (entry.el.firstChild) entry.el.removeChild(entry.el.firstChild);
          for (const n of entry.origNodes) entry.el.appendChild(n);
        }
      }
      entry.applied = false;
    }

    function applyEntry(entry, text, isHtml, mode) {
      restoreEntry(entry);
      entry.lastText = text;
      entry.lastIsHtml = isHtml;
      if (entry.kind === 'title') {
        if (mode === 'replace') document.title = text;
        entry.applied = true;
        return;
      }
      if (entry.kind === 'attr') {
        if (entry.el && entry.el.isConnected) {
          const next = mode === 'bilingual' ? (entry.orig + ' / ' + text) : text;
          entry.el.setAttribute(entry.attrName, next);
          entry.applied = true;
        }
        return;
      }
      if (entry.kind === 'text') {
        const lead = (entry.orig.match(/^\s*/)?.[0]) || '';
        const trail = (entry.orig.match(/\s*$/)?.[0]) || '';
        if (mode === 'bilingual') {
          ensureStyle();
          if (entry.node && entry.node.parentNode) {
            const sp = document.createElement('span');
            sp.setAttribute(TRANS_ATTR, '1');
            sp.setAttribute('dir', 'auto');
            sp.className = 'aether-tr-inline';
            sp.textContent = text;
            entry.node.parentNode.insertBefore(sp, entry.node.nextSibling);
            entry.transEl = sp;
            entry.applied = true;
          }
        } else if (entry.node) {
          entry.node.nodeValue = lead + text + trail;
          entry.applied = true;
        }
        return;
      }
      if (entry.kind === 'html' && entry.el) {
        const tokens = isHtml ? parseSafeTokens(text, entry.inlineMap.length) : null;
        if (mode === 'bilingual') {
          ensureStyle();
          const sp = document.createElement('span');
          sp.setAttribute(TRANS_ATTR, '1');
          sp.setAttribute('dir', 'auto');
          sp.className = 'aether-tr-block';
          if (tokens) {
            const stack = [sp];
            for (const tok of tokens) {
              const parent = stack[stack.length - 1];
              if (tok.k === 'text') {
                parent.appendChild(document.createTextNode(tok.v));
              } else if (tok.k === 'open') {
                const clone = document.createElement(tok.tag);
                const href = safeHttpHref(entry.inlineMap[tok.idx]);
                if (href) clone.setAttribute('href', href);
                parent.appendChild(clone);
                stack.push(clone);
              } else if (tok.k === 'close' && stack.length > 1) {
                stack.pop();
              }
            }
          } else {
            sp.textContent = stripToPlain(text);
          }
          entry.el.appendChild(sp);
          entry.transEl = sp;
          entry.applied = true;
        } else {
          if (tokens) {
            for (const childEl of entry.inlineMap) {
              while (childEl.firstChild) childEl.removeChild(childEl.firstChild);
            }
            while (entry.el.firstChild) entry.el.removeChild(entry.el.firstChild);
            const stack = [entry.el];
            for (const tok of tokens) {
              const parent = stack[stack.length - 1];
              if (tok.k === 'text') {
                parent.appendChild(document.createTextNode(tok.v));
              } else if (tok.k === 'open') {
                const live = entry.inlineMap[tok.idx];
                parent.appendChild(live);
                stack.push(live);
              } else if (tok.k === 'close' && stack.length > 1) {
                stack.pop();
              }
            }
          } else {
            entry.el.textContent = stripToPlain(text);
          }
          entry.applied = true;
        }
      }
    }

    function pushSegment(seg, entry) {
      const len = seg.text.length;
      totalCandidates++;
      if (entries.size >= MAX_SEGMENTS || totalChars + len > MAX_TOTAL_CHARS) {
        skippedCount++;
        return false;
      }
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
    }

    function collect(root, out, isIncremental) {
      if (!isIncremental && titleEntryId === null && document.title && isTranslatable(document.title)) {
        const seg = { id: 0, text: document.title.trim(), isHtml: false, tier: 0 };
        if (pushSegment(seg, { kind: 'title', orig: document.title })) {
          titleEntryId = seg.id;
          out.push(seg);
        }
      }

      function visit(node) {
        if (!node) return;
        if (node.nodeType === 11) {
          for (const ch of node.childNodes) visit(ch);
          return;
        }
        if (node.nodeType === 3) {
          if (seenNodes.has(node)) return;
          const orig = node.nodeValue || '';
          const trimmed = orig.trim();
          if (!isTranslatable(trimmed)) return;
          seenNodes.add(node);
          const seg = { id: 0, text: trimmed, isHtml: false, tier: getTier(node.parentElement, false) };
          if (pushSegment(seg, { kind: 'text', node, orig })) out.push(seg);
          return;
        }
        if (node.nodeType !== 1) return;
        const el = node;
        if (shouldSkipEl(el)) {
          // Still inspect translatable attributes on inputs/buttons that are visible
          if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') {
            const ph = el.getAttribute('placeholder');
            if (ph && isTranslatable(ph) && markAttrSeen(el, 'placeholder')) {
              const seg = { id: 0, text: ph.trim(), isHtml: false, tier: getTier(el, false) };
              if (pushSegment(seg, { kind: 'attr', el, attrName: 'placeholder', orig: ph })) out.push(seg);
            }
            const ty = (el.getAttribute('type') || '').toLowerCase();
            if (el.tagName === 'INPUT' && (ty === 'button' || ty === 'submit' || ty === 'reset')) {
              const val = el.getAttribute('value');
              if (val && isTranslatable(val) && markAttrSeen(el, 'value')) {
                const seg = { id: 0, text: val.trim(), isHtml: false, tier: getTier(el, false) };
                if (pushSegment(seg, { kind: 'attr', el, attrName: 'value', orig: val })) out.push(seg);
              }
            }
          }
          return;
        }
        for (const attr of ATTR_NAMES) {
          const v = el.getAttribute(attr);
          if (v && isTranslatable(v) && markAttrSeen(el, attr)) {
            const seg = { id: 0, text: v.trim(), isHtml: false, tier: getTier(el, false) };
            if (pushSegment(seg, { kind: 'attr', el, attrName: attr, orig: v })) out.push(seg);
          }
        }
        if (BLOCK_TAGS.has(el.tagName)) {
          const info = canSerializeInlineBlock(el);
          if (info) {
            const snap = snapshotInlineBlock(el);
            const seg = { id: 0, text: snap.html, isHtml: true, tier: getTier(el, false) };
            if (pushSegment(seg, {
              kind: 'html',
              el,
              inlineMap: snap.inlineMap,
              inlineOrigChildren: snap.inlineOrigChildren,
              origNodes: snap.origNodes,
              origTextValues: snap.origTextValues,
            })) {
              out.push(seg);
              return;
            }
          }
        }
        if (el.shadowRoot) visit(el.shadowRoot);
        for (const ch of el.childNodes) visit(ch);
      }

      visit(root);
    }

    return {
      extract(isIncremental) {
        const segments = [];
        skippedCount = 0;
        totalCandidates = 0;
        const root = document.body || document.documentElement;
        if (root) collect(root, segments, isIncremental);
        segments.sort((a, b) => a.tier - b.tier || a.id - b.id);
        return {
          segments,
          skippedCount,
          totalCandidates,
          pageLang: (document.documentElement && document.documentElement.lang) ? document.documentElement.lang : null,
          docUrl: location.href,
          controllerReady: true,
        };
      },
      applyChunk(items, mode) {
        currentMode = mode || currentMode;
        for (const item of items) {
          const entry = entries.get(item.id);
          if (!entry || !item.text) continue;
          applyEntry(entry, item.text, !!item.isHtml, currentMode);
        }
      },
      setMode(mode) {
        currentMode = mode || 'replace';
        if (currentMode !== 'bilingual') removeStyle();
        for (const entry of entries.values()) {
          if (entry.lastText !== null) applyEntry(entry, entry.lastText, entry.lastIsHtml, currentMode);
        }
      },
      restore() {
        removeStyle();
        for (const entry of entries.values()) restoreEntry(entry);
        entries.clear();
        try { delete document[STORE_KEY]; } catch (_) {}
      },
    };
  }

  let slot = document[STORE_KEY];
  if (!slot) {
    const CTRL_SYM = Symbol('aetherTranslateController');
    const box = Object.create(null);
    box[CTRL_SYM] = createController();
    slot = Object.freeze({
      extract: (inc) => (box[CTRL_SYM] ? box[CTRL_SYM].extract(inc) : null),
      applyChunk: (items, m) => { if (box[CTRL_SYM]) box[CTRL_SYM].applyChunk(items, m); },
      setMode: (m) => { if (box[CTRL_SYM]) box[CTRL_SYM].setMode(m); },
      restore: () => {
        const c = box[CTRL_SYM];
        delete box[CTRL_SYM];
        if (c) c.restore();
      },
    });
    Object.defineProperty(document, STORE_KEY, {
      value: slot,
      enumerable: false,
      writable: false,
      configurable: true,
    });
  }
  return slot.extract(__AETHER_TRANSLATE_INCREMENTAL__);
})()
