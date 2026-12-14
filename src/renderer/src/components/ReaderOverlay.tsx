import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlignJustify,
  BookOpen,
  Minus,
  Pause,
  Play,
  Plus,
  Square,
  Volume2,
  X,
} from 'lucide-react';
import { useApi, useOverlayCore, useSettingsCore, useToast } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { resolveScheduledTheme, resolveThemePolarity } from '../utils/theme';

type ReaderTheme = 'dark' | 'light' | 'sepia';
type ReaderFont = 'serif' | 'sans' | 'mono' | 'dyslexic';
type ColumnWidth = 'narrow' | 'medium' | 'wide';

type InlineNode =
  | { kind: 'text'; text: string }
  | { kind: 'strong'; children: InlineNode[] }
  | { kind: 'em'; children: InlineNode[] }
  | { kind: 'code'; text: string }
  | { kind: 'link'; href: string; children: InlineNode[] };

type ReaderBlock =
  | { tag: 'h1' | 'h2' | 'h3' | 'p' | 'blockquote' | 'li'; nodes: InlineNode[]; plainText: string }
  | { tag: 'ul' | 'ol'; items: { nodes: InlineNode[]; plainText: string }[]; plainText: string }
  | { tag: 'pre'; plainText: string }
  | { tag: 'img'; src: string; alt: string; plainText: string };

interface ReaderPrefs {
  fontSize?: number;
  lineHeight?: number;
  columnWidth?: ColumnWidth;
  fontFamily?: ReaderFont;
  theme?: ReaderTheme;
}

const READER_PREFS_STORAGE_KEY = 'aether.reader.prefs';
const ALLOWED_BLOCK_TAGS = new Set(['H1', 'H2', 'H3', 'H4', 'P', 'BLOCKQUOTE', 'PRE', 'LI', 'UL', 'OL', 'IMG']);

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

function loadReaderPrefs(): ReaderPrefs {
  try {
    const raw = localStorage.getItem(READER_PREFS_STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as ReaderPrefs;
    return parsed && typeof parsed === 'object' ? parsed : {};
  } catch {
    return {};
  }
}

function saveReaderPrefs(prefs: ReaderPrefs): void {
  try {
    localStorage.setItem(READER_PREFS_STORAGE_KEY, JSON.stringify(prefs));
  } catch {
    // ignore storage errors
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

function extractInlineFromDom(el: Element): InlineNode[] {
  const out: InlineNode[] = [];
  for (const node of Array.from(el.childNodes)) {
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

function renderInlineNodes(
  nodes: InlineNode[],
  onOpenLink: (href: string) => void
): React.ReactNode[] {
  return nodes.map((n, idx) => {
    switch (n.kind) {
      case 'strong':
        return (
          <strong key={idx} className="font-semibold">
            {renderInlineNodes(n.children, onOpenLink)}
          </strong>
        );
      case 'em':
        return (
          <em key={idx} className="italic">
            {renderInlineNodes(n.children, onOpenLink)}
          </em>
        );
      case 'code':
        return (
          <code
            key={idx}
            className="px-1.5 py-0.5 rounded bg-[var(--reader-pill)] border border-[var(--reader-border)] font-mono text-[0.86em]"
          >
            {n.text}
          </code>
        );
      case 'link':
        return (
          <a
            key={idx}
            href={n.href}
            target="_blank"
            rel="noopener noreferrer"
            onClick={(e) => {
              e.preventDefault();
              onOpenLink(n.href);
            }}
            className="text-accent underline underline-offset-2 hover:opacity-85 break-words"
          >
            {renderInlineNodes(n.children, onOpenLink)}
          </a>
        );
      case 'text':
      default:
        return <React.Fragment key={idx}>{n.text}</React.Fragment>;
    }
  });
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
          const tag: Exclude<ReaderBlock['tag'], 'pre' | 'img'> =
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
      const hasBlockDescendant = (el: Element): boolean => {
        for (const desc of Array.from(el.children)) {
          if (ALLOWED_BLOCK_TAGS.has(desc.tagName) || hasBlockDescendant(desc)) {
            return true;
          }
        }
        return false;
      };
      const extractInlineFromNodeList = (nodes: Node[]): InlineNode[] => {
        const out: InlineNode[] = [];
        for (const node of nodes) {
          if (node.nodeType === Node.TEXT_NODE) {
            const val = (node.textContent ?? '').replace(/\s+/g, ' ');
            if (val) out.push({ kind: 'text', text: val });
          } else if (node.nodeType === Node.ELEMENT_NODE) {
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
        }
        return out;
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

export const ReaderOverlay: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { readerContent, setReaderContent } = useOverlayCore();
  const { showToast } = useToast();
  const { t } = useI18n();
  const dialogRef = useRef<HTMLDivElement>(null);
  const articleRef = useRef<HTMLElement>(null);

  const resolveReaderThemeFromSettings = useCallback((): ReaderTheme => {
    const effective = settings.themeScheduleEnabled
      ? resolveScheduledTheme(settings)
      : settings.theme;
    if (effective === 'paper') return 'sepia';
    return resolveThemePolarity(effective) === 'light' ? 'light' : 'dark';
  }, [settings]);

  const initialPrefs = useMemo(() => loadReaderPrefs(), []);

  const [fontSize, setFontSize] = useState<number>(() =>
    typeof initialPrefs.fontSize === 'number'
      ? Math.min(28, Math.max(14, initialPrefs.fontSize))
      : 18
  );
  const [lineHeight, setLineHeight] = useState<number>(() =>
    typeof initialPrefs.lineHeight === 'number'
      ? Math.min(2.2, Math.max(1.3, initialPrefs.lineHeight))
      : 1.7
  );
  const [columnWidth, setColumnWidth] = useState<ColumnWidth>(
    () => initialPrefs.columnWidth ?? 'medium'
  );
  const [fontFamily, setFontFamily] = useState<ReaderFont>(
    () => initialPrefs.fontFamily ?? 'serif'
  );
  const [theme, setTheme] = useState<ReaderTheme>(
    () => initialPrefs.theme ?? resolveReaderThemeFromSettings()
  );
  const [hasExplicitTheme, setHasExplicitTheme] = useState<boolean>(() =>
    Boolean(initialPrefs.theme)
  );
  const [readProgress, setReadProgress] = useState(0);

  useEffect(() => {
    if (!hasExplicitTheme) {
      setTheme(resolveReaderThemeFromSettings());
    }
  }, [hasExplicitTheme, resolveReaderThemeFromSettings]);

  useEffect(() => {
    saveReaderPrefs({
      fontSize,
      lineHeight,
      columnWidth,
      fontFamily,
      ...(hasExplicitTheme ? { theme } : {}),
    });
  }, [fontSize, lineHeight, columnWidth, fontFamily, theme, hasExplicitTheme]);

  // Web Speech API Read-Aloud (TTS)
  const [ttsState, setTtsState] = useState<'idle' | 'playing' | 'paused'>('idle');
  const [ttsRate, setTtsRate] = useState(1);
  const ttsSupported = typeof window !== 'undefined' && 'speechSynthesis' in window;
  const ttsQueueRef = useRef<string[]>([]);
  const ttsIndexRef = useRef(0);
  const ttsSessionRef = useRef(0);

  const stopTts = useCallback(() => {
    ttsSessionRef.current += 1;
    if (ttsSupported) {
      try {
        window.speechSynthesis.cancel();
      } catch {
        // ignore
      }
    }
    setTtsState('idle');
    ttsIndexRef.current = 0;
  }, [ttsSupported]);

  useFocusTrap(Boolean(readerContent), dialogRef, {
    onEscape: () => {
      stopTts();
      setReaderContent(null);
    },
  });

  useEffect(() => {
    if (readerContent) {
      dialogRef.current?.focus({ preventScroll: true });
    }
  }, [readerContent]);

  useEffect(() => {
    setReadProgress(0);
    if (articleRef.current) {
      articleRef.current.scrollTop = 0;
    }
    return () => {
      stopTts();
    };
  }, [readerContent?.tabId, stopTts]);

  const blocks = useMemo(
    () =>
      readerContent
        ? parseSafeReaderBlocks(readerContent.contentHtml, readerContent.textContent)
        : [],
    [readerContent]
  );

  if (!readerContent) return null;

  const speakFromIndex = (startIdx: number, rate: number) => {
    if (!ttsSupported || typeof SpeechSynthesisUtterance === 'undefined') return;
    const synth = window.speechSynthesis;
    const queue = [readerContent.title, ...blocks.map((b) => b.plainText).filter(Boolean)];
    ttsQueueRef.current = queue;
    if (startIdx >= queue.length) {
      stopTts();
      return;
    }

    const sessionId = ++ttsSessionRef.current;
    synth.cancel();

    const speakNext = (idx: number) => {
      if (ttsSessionRef.current !== sessionId || idx >= queue.length) {
        if (ttsSessionRef.current === sessionId) {
          setTtsState('idle');
          ttsIndexRef.current = 0;
        }
        return;
      }
      ttsIndexRef.current = idx;
      const chunk = (queue[idx] ?? '').slice(0, 4000);
      if (!chunk) {
        speakNext(idx + 1);
        return;
      }
      const utterance = new SpeechSynthesisUtterance(chunk);
      utterance.rate = rate;
      utterance.onend = () => speakNext(idx + 1);
      utterance.onerror = () => {
        if (ttsSessionRef.current === sessionId) {
          setTtsState('idle');
        }
      };
      synth.speak(utterance);
    };

    setTtsState('playing');
    speakNext(startIdx);
  };

  const startOrToggleTts = () => {
    if (!ttsSupported) return;
    const synth = window.speechSynthesis;
    if (ttsState === 'playing') {
      synth.pause();
      setTtsState('paused');
      return;
    }
    if (ttsState === 'paused') {
      synth.resume();
      setTtsState('playing');
      return;
    }
    speakFromIndex(0, ttsRate);
  };

  const cycleTtsRate = () => {
    const rates = [0.75, 1, 1.25, 1.5, 2];
    const next = rates[(rates.indexOf(ttsRate) + 1) % rates.length] ?? 1;
    setTtsRate(next);
    if (ttsState === 'playing' || ttsState === 'paused') {
      speakFromIndex(ttsIndexRef.current, next);
    }
  };

  const readerThemeVars: Record<ReaderTheme, React.CSSProperties> = {
    dark: settings.highContrast
      ? ({
          '--reader-bg': '#000000',
          '--reader-fg': '#ffffff',
          '--reader-border': 'rgba(255,255,255,0.45)',
          '--reader-hover': '#1b1f2a',
          '--reader-pill': '#11131a',
          '--aether-accent': '#4f46e5',
          '--aether-accent-text': '#c7d2fe',
          '--aether-accent-fg': '#ffffff',
          '--aether-accent-ring': 'rgba(165, 180, 252, 0.45)',
          '--aether-warning-fg': '#fef08a',
          '--aether-success-fg': '#a7f3d0',
        } as React.CSSProperties)
      : ({
          '--reader-bg': '#0e1117',
          '--reader-fg': '#e5e7eb',
          '--reader-border': 'rgba(255,255,255,0.1)',
          '--reader-hover': '#1c212c',
          '--reader-pill': '#161b24',
          '--aether-accent': '#4f46e5',
          '--aether-accent-text': '#a5b4fc',
          '--aether-accent-fg': '#ffffff',
          '--aether-accent-ring': 'rgba(129, 140, 248, 0.36)',
          '--aether-warning-fg': '#fbbf24',
          '--aether-success-fg': '#34d399',
        } as React.CSSProperties),
    light: settings.highContrast
      ? ({
          '--reader-bg': '#ffffff',
          '--reader-fg': '#000000',
          '--reader-border': '#0f172a',
          '--reader-hover': '#e2e8f0',
          '--reader-pill': '#f1f5f9',
          '--aether-accent': '#3730a3',
          '--aether-accent-text': '#312e81',
          '--aether-accent-fg': '#ffffff',
          '--aether-accent-ring': 'rgba(49, 46, 129, 0.35)',
          '--aether-warning-fg': '#713f12',
          '--aether-success-fg': '#064e3b',
        } as React.CSSProperties)
      : ({
          '--reader-bg': '#fafafa',
          '--reader-fg': '#18181b',
          '--reader-border': 'rgba(15,23,42,0.12)',
          '--reader-hover': '#eef1f6',
          '--reader-pill': '#f1f5f9',
          '--aether-accent': '#4338ca',
          '--aether-accent-text': '#3730a3',
          '--aether-accent-fg': '#ffffff',
          '--aether-accent-ring': 'rgba(67, 56, 202, 0.28)',
          '--aether-warning-fg': '#92400e',
          '--aether-success-fg': '#065f46',
        } as React.CSSProperties),
    sepia: settings.highContrast
      ? ({
          '--reader-bg': '#faf4e8',
          '--reader-fg': '#1a140d',
          '--reader-border': 'rgba(26,20,13,0.45)',
          '--reader-hover': '#eadcc0',
          '--reader-pill': '#eee2c7',
          '--aether-accent': '#3730a3',
          '--aether-accent-text': '#312e81',
          '--aether-accent-fg': '#ffffff',
          '--aether-accent-ring': 'rgba(49, 46, 129, 0.35)',
          '--aether-warning-fg': '#78350f',
          '--aether-success-fg': '#064e3b',
        } as React.CSSProperties)
      : ({
          '--reader-bg': '#f5ecd7',
          '--reader-fg': '#3b2f20',
          '--reader-border': 'rgba(59,47,32,0.16)',
          '--reader-hover': '#eadcc0',
          '--reader-pill': '#eee2c7',
          '--aether-accent': '#4338ca',
          '--aether-accent-text': '#312e81',
          '--aether-accent-fg': '#ffffff',
          '--aether-accent-ring': 'rgba(67, 56, 202, 0.28)',
          '--aether-warning-fg': '#78350f',
          '--aether-success-fg': '#064e3b',
        } as React.CSSProperties),
  };

  const widthClass: Record<ColumnWidth, string> = {
    narrow: 'max-w-xl',
    medium: 'max-w-2xl',
    wide: 'max-w-4xl',
  };

  const fontStyle: React.CSSProperties =
    fontFamily === 'serif'
      ? { fontFamily: 'Georgia, Cambria, "Times New Roman", serif' }
      : fontFamily === 'mono'
        ? { fontFamily: 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace' }
        : fontFamily === 'dyslexic'
          ? { fontFamily: "'OpenDyslexic', 'Verdana', 'Tahoma', sans-serif", letterSpacing: '0.03em' }
          : { fontFamily: 'Inter, "Segoe UI", system-ui, sans-serif' };

  const handleScroll = (e: React.UIEvent<HTMLElement>) => {
    const el = e.currentTarget;
    const maxScroll = el.scrollHeight - el.clientHeight;
    if (maxScroll <= 0) {
      setReadProgress(100);
      return;
    }
    const pct = Math.min(100, Math.max(0, Math.round((el.scrollTop / maxScroll) * 100)));
    setReadProgress(pct);
  };

  const openArticleLink = (href: string) => {
    void api.tabs
      .create({ url: href, activate: true })
      .catch(() => showToast(t('common.actionFailed'), 'error'));
  };

  return (
    <div
      ref={dialogRef}
      tabIndex={-1}
      role="dialog"
      aria-modal="true"
      aria-label={t('reader.title')}
      style={readerThemeVars[theme]}
      className="absolute inset-0 z-30 flex flex-col overflow-hidden bg-[var(--reader-bg)] text-[var(--reader-fg)]"
    >
      {/* Reader Controls Bar */}
      <div className="flex items-center justify-between gap-2 px-4 min-h-[48px] py-1.5 border-b border-[var(--reader-border)] shrink-0 flex-wrap">
        <div className="flex items-center gap-2 text-[12px] opacity-85">
          <BookOpen className="w-4 h-4 text-accent shrink-0" />
          <span className="font-semibold">{t('reader.title')}</span>
          {readerContent.readingTimeMinutes > 0 && (
            <span>
              • {readerContent.readingTimeMinutes} {t('reader.minRead')}
            </span>
          )}
          {readerContent.wordCount > 0 && (
            <span>
              • {readerContent.wordCount} {t('reader.words')}
            </span>
          )}
          <span className="text-[11px] opacity-75 tabular-nums">
            • {t('reader.progress', { percent: readProgress })}
          </span>
        </div>

        <div className="flex items-center gap-2 flex-wrap">
          {/* Web Speech Read Aloud (TTS) */}
          {ttsSupported && (
            <div className="flex items-center gap-0.5 border border-[var(--reader-border)] rounded-lg px-1 py-0.5 text-[11px]">
              <button
                type="button"
                onClick={startOrToggleTts}
                aria-label={ttsState === 'playing' ? t('media.pause') : t('media.play')}
                title={ttsState === 'playing' ? t('media.pause') : t('media.play')}
                className="flex items-center gap-1 px-1.5 py-0.5 rounded hover:bg-[var(--reader-hover)]"
              >
                {ttsState === 'playing' ? (
                  <Pause className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />
                ) : (
                  <Play className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />
                )}
                <Volume2 className="w-3 h-3 opacity-75" />
              </button>
              {ttsState !== 'idle' && (
                <button
                  type="button"
                  onClick={stopTts}
                  aria-label={t('toolbar.stop')}
                  title={t('toolbar.stop')}
                  className="p-1 rounded hover:bg-[var(--reader-hover)]"
                >
                  <Square className="w-3 h-3" />
                </button>
              )}
              <button
                type="button"
                onClick={cycleTtsRate}
                aria-label={t('reader.ttsSpeed', { rate: ttsRate })}
                title={t('reader.ttsSpeed', { rate: ttsRate })}
                className="px-1.5 py-0.5 rounded hover:bg-[var(--reader-hover)] font-mono text-[11px]"
              >
                {ttsRate}x
              </button>
            </div>
          )}

          {/* Font size */}
          <div className="flex items-center gap-1 border border-[var(--reader-border)] rounded-lg px-1 py-0.5">
            <button
              type="button"
              onClick={() => setFontSize((s) => Math.max(14, s - 2))}
              className="p-1 rounded hover:bg-[var(--reader-hover)]"
              aria-label={t('reader.decreaseFont')}
              title={t('reader.decreaseFont')}
            >
              <Minus className="w-3.5 h-3.5" />
            </button>
            <span className="text-[11px] font-mono w-6 text-center tabular-nums">{fontSize}</span>
            <button
              type="button"
              onClick={() => setFontSize((s) => Math.min(28, s + 2))}
              className="p-1 rounded hover:bg-[var(--reader-hover)]"
              aria-label={t('reader.increaseFont')}
              title={t('reader.increaseFont')}
            >
              <Plus className="w-3.5 h-3.5" />
            </button>
          </div>

          {/* Line Height Cycle */}
          <button
            type="button"
            onClick={() =>
              setLineHeight((lh) => (lh < 1.6 ? 1.7 : lh < 1.9 ? 2.0 : 1.45))
            }
            aria-label={t('reader.lineHeight')}
            title={t('reader.lineHeight')}
            className="flex items-center gap-1 px-2 py-1 rounded-lg border border-[var(--reader-border)] text-[11px] font-mono hover:bg-[var(--reader-hover)]"
          >
            <AlignJustify className="w-3 h-3" />
            {lineHeight.toFixed(1)}
          </button>

          {/* Column Width */}
          <div className="flex items-center rounded-lg border border-[var(--reader-border)] overflow-hidden text-[11px] font-semibold">
            {(
              [
                { id: 'narrow', label: t('reader.widthNarrow'), short: t('reader.widthNarrowShort') },
                { id: 'medium', label: t('reader.widthMedium'), short: t('reader.widthMediumShort') },
                { id: 'wide', label: t('reader.widthWide'), short: t('reader.widthWideShort') },
              ] as const
            ).map((w) => (
              <button
                key={w.id}
                type="button"
                aria-label={w.label}
                title={w.label}
                aria-pressed={columnWidth === w.id}
                onClick={() => setColumnWidth(w.id)}
                className={`px-2 py-1 uppercase ${
                  columnWidth === w.id
                    ? 'bg-accent text-[var(--aether-accent-fg)]'
                    : 'opacity-75 hover:opacity-100 hover:bg-[var(--reader-hover)]'
                }`}
              >
                {w.short}
              </button>
            ))}
          </div>

          {/* Font Family (Serif / Sans / Mono / Dyslexic) */}
          <div className="flex items-center rounded-lg border border-[var(--reader-border)] overflow-hidden text-[11px]">
            {(
              [
                { id: 'serif', label: t('reader.serif') },
                { id: 'sans', label: t('reader.sans') },
                { id: 'mono', label: t('reader.mono') },
                { id: 'dyslexic', label: t('reader.dyslexic') },
              ] as const
            ).map((f) => (
              <button
                key={f.id}
                type="button"
                aria-pressed={fontFamily === f.id}
                onClick={() => setFontFamily(f.id)}
                className={`px-2 py-1 ${
                  fontFamily === f.id
                    ? 'bg-accent text-[var(--aether-accent-fg)]'
                    : 'opacity-80 hover:opacity-100 hover:bg-[var(--reader-hover)]'
                }`}
              >
                {f.label}
              </button>
            ))}
          </div>

          {/* Theme */}
          <div className="flex items-center gap-1">
            {(
              [
                { id: 'light', bg: '#fafafa', label: t('settings.themeLight') },
                { id: 'sepia', bg: '#f5ecd7', label: t('reader.sepia') },
                { id: 'dark', bg: '#0e1117', label: t('settings.themeDark') },
              ] as const
            ).map((th) => (
              <button
                key={th.id}
                type="button"
                aria-label={th.label}
                aria-pressed={theme === th.id}
                title={th.label}
                onClick={() => {
                  setHasExplicitTheme(true);
                  setTheme(th.id);
                }}
                className={`w-5 h-5 rounded-full border ${
                  theme === th.id
                    ? 'ring-2 ring-accent border-[var(--reader-fg)]'
                    : 'border-[var(--reader-border)]'
                }`}
                style={{ backgroundColor: th.bg }}
              />
            ))}
          </div>

          <button
            type="button"
            onClick={() => {
              stopTts();
              setReaderContent(null);
            }}
            className="flex items-center gap-1 px-2.5 py-1 rounded-lg bg-[var(--reader-pill)] hover:bg-[var(--reader-hover)] border border-[var(--reader-border)] text-[12px]"
          >
            <X className="w-3.5 h-3.5" />
            {t('common.exit')}
          </button>
        </div>
      </div>

      {/* Top Reading-Progress Bar */}
      <div
        role="progressbar"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={readProgress}
        aria-label={t('reader.progress', { percent: readProgress })}
        className="h-[3px] w-full bg-[var(--reader-pill)] shrink-0"
      >
        <div
          className="h-full w-full origin-left bg-accent transition-transform duration-150"
          style={{ transform: `scaleX(${readProgress / 100})` }}
        />
      </div>

      {/* Article Body */}
      <article
        ref={articleRef}
        onScroll={handleScroll}
        className="flex-1 overflow-y-auto px-6 py-10"
      >
        <div
          className={`${widthClass[columnWidth]} mx-auto select-text`}
          style={{
            fontSize: `${fontSize}px`,
            lineHeight,
            ...fontStyle,
          }}
        >
          <h1 className="text-3xl font-bold tracking-tight mb-3 leading-tight">
            {readerContent.title}
          </h1>
          {(readerContent.byline || readerContent.siteName) && (
            <div className="text-sm opacity-70 mb-8 pb-4 border-b border-[var(--reader-border)]">
              {[readerContent.byline, readerContent.siteName].filter(Boolean).join(' • ')}
            </div>
          )}

          <div className="space-y-4">
            {blocks.map((block, idx) => {
              switch (block.tag) {
                case 'h1':
                  return (
                    <h2 key={idx} className="text-2xl font-bold tracking-tight pt-4">
                      {renderInlineNodes(block.nodes, openArticleLink)}
                    </h2>
                  );
                case 'h2':
                  return (
                    <h2 key={idx} className="text-xl font-bold tracking-tight pt-3">
                      {renderInlineNodes(block.nodes, openArticleLink)}
                    </h2>
                  );
                case 'h3':
                  return (
                    <h3 key={idx} className="text-lg font-semibold pt-2">
                      {renderInlineNodes(block.nodes, openArticleLink)}
                    </h3>
                  );
                case 'blockquote':
                  return (
                    <blockquote
                      key={idx}
                      className="pl-4 border-l-4 border-accent/60 italic opacity-85 my-4"
                    >
                      {renderInlineNodes(block.nodes, openArticleLink)}
                    </blockquote>
                  );
                case 'pre':
                  return (
                    <pre
                      key={idx}
                      className="p-3.5 rounded-xl border border-[var(--reader-border)] bg-[var(--reader-pill)] overflow-x-auto text-[0.85em] font-mono leading-snug"
                    >
                      <code>{block.plainText}</code>
                    </pre>
                  );
                case 'ul':
                  return (
                    <ul key={idx} className="list-disc pl-6 space-y-1.5 my-2">
                      {block.items.map((item, itemIdx) => (
                        <li key={itemIdx}>{renderInlineNodes(item.nodes, openArticleLink)}</li>
                      ))}
                    </ul>
                  );
                case 'ol':
                  return (
                    <ol key={idx} className="list-decimal pl-6 space-y-1.5 my-2">
                      {block.items.map((item, itemIdx) => (
                        <li key={itemIdx}>{renderInlineNodes(item.nodes, openArticleLink)}</li>
                      ))}
                    </ol>
                  );
                case 'li':
                  return (
                    <div key={idx} className="flex gap-2.5 pl-2">
                      <span className="opacity-60 select-none">•</span>
                      <span>{renderInlineNodes(block.nodes, openArticleLink)}</span>
                    </div>
                  );
                case 'img':
                  return (
                    <figure key={idx} className="my-5 space-y-1.5">
                      <img
                        src={block.src}
                        alt={block.alt}
                        loading="lazy"
                        className="max-w-full max-h-[520px] rounded-xl border border-[var(--reader-border)] mx-auto object-contain"
                      />
                      {block.alt && (
                        <figcaption className="text-center text-[12px] opacity-70">
                          {block.alt}
                        </figcaption>
                      )}
                    </figure>
                  );
                default:
                  return (
                    <p key={idx}>{renderInlineNodes(block.nodes, openArticleLink)}</p>
                  );
              }
            })}
          </div>
        </div>
      </article>
    </div>
  );
};
