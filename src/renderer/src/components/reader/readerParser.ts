import type { InlineNode, ReaderBlock } from './readerTypes';

const ALLOWED_BLOCK_TAGS = new Set([
  'H1',
  'H2',
  'H3',
  'H4',
  'P',
  'BLOCKQUOTE',
  'PRE',
  'LI',
  'UL',
  'OL',
  'IMG',
]);

const INLINE_WRAPPER_TAGS = new Set([
  'STRONG',
  'B',
  'EM',
  'I',
  'CODE',
  'A',
  'SPAN',
  'SMALL',
  'MARK',
  'SUP',
  'SUB',
  'S',
  'U',
  'ABBR',
  'TIME',
  'CITE',
]);

function isSafeHttpUrl(raw: string): boolean {
  const trimmed = raw.trim();
  if (!/^https?:\/\//i.test(trimmed)) return false;
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === 'http:' || parsed.protocol === 'https:';
  } catch {
    return false;
  }
}

function parseInlineString(text: string): InlineNode[] {
  const nodes: InlineNode[] = [];
  const tokenRegex =
    /(`[^`\n]+`|\[[^\]\n]+\]\([^)\n]+\)|\*\*[^*\n]+\*\*|__[^_\n]+__|\*[^*\n]+\*|_[^_\n]+_)/g;
  let lastIndex = 0;

  for (const match of text.matchAll(tokenRegex)) {
    const idx = match.index ?? 0;
    if (idx > lastIndex) {
      nodes.push({ kind: 'text', text: text.slice(lastIndex, idx) });
    }
    const token = match[0] ?? '';

    if (token.startsWith('`') && token.endsWith('`') && token.length >= 2) {
      nodes.push({ kind: 'code', text: token.slice(1, -1) });
    } else if (token.startsWith('[')) {
      const sep = token.indexOf('](');
      const label = sep >= 0 ? token.slice(1, sep) : '';
      const href = sep >= 0 ? token.slice(sep + 2, -1).trim() : '';
      if (isSafeHttpUrl(href)) {
        nodes.push({ kind: 'link', href, children: [{ kind: 'text', text: label }] });
      } else {
        nodes.push({ kind: 'text', text: token });
      }
    } else if (
      (token.startsWith('**') && token.endsWith('**')) ||
      (token.startsWith('__') && token.endsWith('__'))
    ) {
      nodes.push({ kind: 'strong', children: [{ kind: 'text', text: token.slice(2, -2) }] });
    } else if (
      (token.startsWith('*') && token.endsWith('*')) ||
      (token.startsWith('_') && token.endsWith('_'))
    ) {
      nodes.push({ kind: 'em', children: [{ kind: 'text', text: token.slice(1, -1) }] });
    } else {
      nodes.push({ kind: 'text', text: token });
    }

    lastIndex = idx + token.length;
  }

  if (lastIndex < text.length) {
    nodes.push({ kind: 'text', text: text.slice(lastIndex) });
  }
  return nodes;
}

function extractInlineFromNodeList(nodes: Node[]): InlineNode[] {
  const out: InlineNode[] = [];
  for (const node of nodes) {
    if (node.nodeType === Node.TEXT_NODE) {
      const val = (node.textContent ?? '').replace(/\s+/g, ' ');
      if (val) out.push({ kind: 'text', text: val });
      continue;
    }
    if (node.nodeType !== Node.ELEMENT_NODE) continue;
    const childEl = node as Element;
    const tag = childEl.tagName.toLowerCase();
    if (tag === 'strong' || tag === 'b') {
      out.push({ kind: 'strong', children: extractInlineFromDom(childEl) });
    } else if (tag === 'em' || tag === 'i') {
      out.push({ kind: 'em', children: extractInlineFromDom(childEl) });
    } else if (tag === 'code') {
      const codeText = (childEl.textContent ?? '').trim();
      if (codeText) out.push({ kind: 'code', text: codeText });
    } else if (tag === 'a') {
      const href = childEl.getAttribute('href') ?? '';
      const children = extractInlineFromDom(childEl);
      if (isSafeHttpUrl(href)) {
        out.push({ kind: 'link', href, children });
      } else {
        out.push(...children);
      }
    } else {
      out.push(...extractInlineFromDom(childEl));
    }
  }
  return out;
}

function extractInlineFromDom(el: Element): InlineNode[] {
  return extractInlineFromNodeList(Array.from(el.childNodes));
}

function hasBlockDescendant(el: Element): boolean {
  for (const desc of Array.from(el.children)) {
    if (ALLOWED_BLOCK_TAGS.has(desc.tagName) || hasBlockDescendant(desc)) {
      return true;
    }
  }
  return false;
}

export function parseSafeReaderBlocks(contentHtml?: string, textContent?: string): ReaderBlock[] {
  const raw = (contentHtml || '').trim();

  // 1. Structured JSON blocks from Rust webview2_hooks (`[{ tag, text, src?, alt? }]`)
  if (raw.startsWith('[')) {
    try {
      const parsed = JSON.parse(raw);
      if (Array.isArray(parsed)) {
        const blocks: ReaderBlock[] = [];
        for (const item of parsed) {
          if (!item || typeof item !== 'object') continue;
          const tagRaw = String((item as { tag?: string }).tag || 'p').toLowerCase();
          if (tagRaw === 'img') {
            const src = String((item as { src?: string }).src || '');
            const alt = String((item as { alt?: string }).alt || '');
            if (isSafeHttpUrl(src)) {
              blocks.push({ tag: 'img', src, alt, plainText: alt });
            }
            continue;
          }
          const rawText = (item as { text?: string }).text;
          if (typeof rawText !== 'string') continue;
          const text = rawText.trim();
          if (!text) continue;
          if (tagRaw === 'pre') {
            blocks.push({ tag: 'pre', plainText: text });
            continue;
          }
          const tag: Exclude<ReaderBlock['tag'], 'pre' | 'img' | 'ul' | 'ol'> =
            tagRaw === 'h1' ||
            tagRaw === 'h2' ||
            tagRaw === 'h3' ||
            tagRaw === 'blockquote' ||
            tagRaw === 'li'
              ? tagRaw
              : tagRaw === 'h4'
                ? 'h3'
                : 'p';
          blocks.push({ tag, nodes: parseInlineString(text), plainText: text });
        }
        if (blocks.length > 0) return blocks;
      }
    } catch {
      // fall through to HTML / plain text parsing
    }
  }

  // 2. Safe HTML DOM parsing (zero script execution, zero dangerouslySetInnerHTML)
  if (raw && typeof DOMParser !== 'undefined' && raw.includes('<')) {
    try {
      const doc = new DOMParser().parseFromString(raw, 'text/html');
      doc
        .querySelectorAll('script, style, iframe, object, embed, noscript, svg')
        .forEach((n) => n.remove());
      const blocks: ReaderBlock[] = [];
      const pushNestedImages = (el: Element) => {
        el.querySelectorAll('img').forEach((imgEl) => {
          const src = imgEl.getAttribute('src') ?? '';
          const alt = (imgEl.getAttribute('alt') ?? '').trim();
          if (isSafeHttpUrl(src)) {
            blocks.push({ tag: 'img', src, alt, plainText: alt });
          }
        });
      };

      const walk = (node: Element) => {
        const inlineBuffer: Node[] = [];
        const flushInlineBuffer = () => {
          if (inlineBuffer.length === 0) return;
          const rawText = inlineBuffer
            .map((n) => n.textContent ?? '')
            .join('')
            .replace(/\s+/g, ' ')
            .trim();
          const buffered = inlineBuffer.splice(0, inlineBuffer.length);
          if (!rawText) return;
          blocks.push({
            tag: 'p',
            nodes: extractInlineFromNodeList(buffered),
            plainText: rawText,
          });
        };

        for (const childNode of Array.from(node.childNodes)) {
          if (childNode.nodeType === Node.TEXT_NODE) {
            inlineBuffer.push(childNode);
            continue;
          }
          if (childNode.nodeType !== Node.ELEMENT_NODE) continue;
          const child = childNode as Element;

          if (ALLOWED_BLOCK_TAGS.has(child.tagName)) {
            flushInlineBuffer();
            if (child.tagName === 'IMG') {
              const src = child.getAttribute('src') ?? '';
              const alt = (child.getAttribute('alt') ?? '').trim();
              if (isSafeHttpUrl(src)) {
                blocks.push({ tag: 'img', src, alt, plainText: alt });
              }
              continue;
            }
            if (child.tagName === 'UL' || child.tagName === 'OL') {
              const listItems = Array.from(child.children).filter((c) => c.tagName === 'LI');
              if (listItems.length > 0) {
                const items: { nodes: InlineNode[]; plainText: string }[] = [];
                for (const li of listItems) {
                  const liText = (li.textContent || '').replace(/\s+/g, ' ').trim();
                  if (liText) {
                    items.push({
                      nodes: extractInlineFromDom(li),
                      plainText: liText,
                    });
                  }
                }
                if (items.length > 0) {
                  blocks.push({
                    tag: child.tagName.toLowerCase() as 'ul' | 'ol',
                    items,
                    plainText: items.map((item) => item.plainText).join('. '),
                  });
                }
                for (const li of listItems) {
                  pushNestedImages(li);
                }
              } else {
                walk(child);
              }
              continue;
            }
            const text = (child.textContent || '').replace(/\s+/g, ' ').trim();
            if (text) {
              const lower = child.tagName.toLowerCase();
              if (lower === 'pre') {
                blocks.push({ tag: 'pre', plainText: child.textContent || text });
              } else {
                const tag: Exclude<ReaderBlock['tag'], 'pre' | 'img' | 'ul' | 'ol'> =
                  lower === 'h4'
                    ? 'h3'
                    : (lower as Exclude<ReaderBlock['tag'], 'pre' | 'img' | 'ul' | 'ol'>);
                blocks.push({
                  tag,
                  nodes: extractInlineFromDom(child),
                  plainText: text,
                });
              }
            }
            if (child.tagName !== 'PRE') {
              pushNestedImages(child);
            }
          } else if (INLINE_WRAPPER_TAGS.has(child.tagName) && !hasBlockDescendant(child)) {
            inlineBuffer.push(child);
          } else {
            flushInlineBuffer();
            walk(child);
          }
        }
        flushInlineBuffer();
      };
      walk(doc.body);
      if (blocks.length > 0) return blocks;
    } catch {
      // fall through to plain text
    }
  }

  // 3. Plain text paragraph fallback
  return (textContent || '')
    .split(/\n{2,}/)
    .map((p) => p.trim())
    .filter(Boolean)
    .map((text) => ({ tag: 'p' as const, nodes: parseInlineString(text), plainText: text }));
}
