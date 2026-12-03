import React, { useEffect, useMemo, useRef, useState } from 'react';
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
import { useOverlay, useSettings } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { resolveScheduledTheme, resolveThemePolarity } from '../utils/theme';

type ReaderTheme = 'dark' | 'light' | 'sepia';
type ReaderFont = 'serif' | 'sans' | 'mono' | 'dyslexic';
type ColumnWidth = 'narrow' | 'medium' | 'wide';

interface ReaderBlock {
  tag: 'h1' | 'h2' | 'h3' | 'p' | 'blockquote' | 'pre' | 'li';
  text: string;
}

const ALLOWED_BLOCK_TAGS = new Set(['H1', 'H2', 'H3', 'H4', 'P', 'BLOCKQUOTE', 'PRE', 'LI']);

function parseSafeReaderBlocks(contentHtml?: string, textContent?: string): ReaderBlock[] {
  const raw = (contentHtml || '').trim();

  // 1. Structured JSON blocks from Rust webview2_hooks (`[{ tag, text }]`)
  if (raw.startsWith('[')) {
    try {
      const parsed = JSON.parse(raw);
      if (Array.isArray(parsed)) {
        const blocks: ReaderBlock[] = [];
        for (const item of parsed) {
          if (!item || typeof item.text !== 'string') continue;
          const text = item.text.trim();
          if (!text) continue;
          const tagRaw = String(item.tag || 'p').toLowerCase();
          const tag: ReaderBlock['tag'] =
            tagRaw === 'h1' ||
            tagRaw === 'h2' ||
            tagRaw === 'h3' ||
            tagRaw === 'blockquote' ||
            tagRaw === 'pre' ||
            tagRaw === 'li'
              ? tagRaw
              : tagRaw === 'h4'
                ? 'h3'
                : 'p';
          blocks.push({ tag, text });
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
      const walk = (node: Element) => {
        for (const child of Array.from(node.children)) {
          if (ALLOWED_BLOCK_TAGS.has(child.tagName)) {
            const text = (child.textContent || '').replace(/\s+/g, ' ').trim();
            if (text) {
              const lower = child.tagName.toLowerCase();
              const tag: ReaderBlock['tag'] =
                lower === 'h4' ? 'h3' : (lower as ReaderBlock['tag']);
              blocks.push({ tag, text });
            }
          } else {
            walk(child);
          }
        }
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
    .map((text) => ({ tag: 'p' as const, text }));
}

export const ReaderOverlay: React.FC = () => {
  const { settings } = useSettings();
  const { readerContent, setReaderContent } = useOverlay();
  const { t } = useI18n();
  const dialogRef = useRef<HTMLDivElement>(null);

  const resolveReaderThemeFromSettings = (): ReaderTheme => {
    const effective = settings.themeScheduleEnabled
      ? resolveScheduledTheme(settings)
      : settings.theme;
    if (effective === 'paper') return 'sepia';
    return resolveThemePolarity(effective) === 'light' ? 'light' : 'dark';
  };

  const [fontSize, setFontSize] = useState(18);
  const [lineHeight, setLineHeight] = useState(1.7);
  const [columnWidth, setColumnWidth] = useState<ColumnWidth>('medium');
  const [fontFamily, setFontFamily] = useState<ReaderFont>('serif');
  const [theme, setTheme] = useState<ReaderTheme>(resolveReaderThemeFromSettings);

  useEffect(() => {
    setTheme(resolveReaderThemeFromSettings());
  }, [
    settings.theme,
    settings.themeScheduleEnabled,
    settings.themeScheduleLightStart,
    settings.themeScheduleDarkStart,
    settings.themeScheduleLightTheme,
    settings.themeScheduleDarkTheme,
  ]);

  useFocusTrap(Boolean(readerContent), dialogRef, {
    onEscape: () => {
      stopTts();
      setReaderContent(null);
    },
  });

  // Web Speech API Read-Aloud (TTS)
  const [ttsState, setTtsState] = useState<'idle' | 'playing' | 'paused'>('idle');
  const [ttsRate, setTtsRate] = useState(1);
  const ttsSupported = typeof window !== 'undefined' && 'speechSynthesis' in window;

  const stopTts = () => {
    if (ttsSupported) {
      try {
        window.speechSynthesis.cancel();
      } catch {
        // ignore
      }
    }
    setTtsState('idle');
  };

  useEffect(() => {
    return () => {
      if (typeof window !== 'undefined' && 'speechSynthesis' in window) {
        try {
          window.speechSynthesis.cancel();
        } catch {
          // ignore
        }
      }
    };
  }, [readerContent?.tabId]);

  const blocks = useMemo(
    () =>
      readerContent
        ? parseSafeReaderBlocks(readerContent.contentHtml, readerContent.textContent)
        : [],
    [readerContent]
  );

  if (!readerContent) return null;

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
    synth.cancel();
    const fullText = [readerContent.title, ...blocks.map((b) => b.text)].join('. ');
    const utterance = new SpeechSynthesisUtterance(fullText.slice(0, 32_000));
    utterance.rate = ttsRate;
    utterance.onend = () => setTtsState('idle');
    utterance.onerror = () => setTtsState('idle');
    synth.speak(utterance);
    setTtsState('playing');
  };

  const cycleTtsRate = () => {
    const rates = [0.75, 1, 1.25, 1.5, 2];
    const next = rates[(rates.indexOf(ttsRate) + 1) % rates.length];
    setTtsRate(next);
    if (ttsState === 'playing') {
      stopTts();
    }
  };

  const themeClasses: Record<ReaderTheme, string> = settings.highContrast
    ? {
        dark: 'bg-[#000000] text-[#ffffff]',
        light: 'bg-[#ffffff] text-[#000000]',
        sepia: 'bg-[#faf4e8] text-[#1a140d]',
      }
    : {
        dark: 'bg-[#0e1117] text-[#e5e7eb]',
        light: 'bg-[#fafafa] text-[#18181b]',
        sepia: 'bg-[#f5ecd7] text-[#3b2f20]',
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

  return (
    <div
      ref={dialogRef}
      role="dialog"
      aria-modal="true"
      aria-label={t('reader.title')}
      className={`absolute inset-0 z-30 flex flex-col overflow-hidden ${themeClasses[theme]}`}
    >
      {/* Reader Controls Bar */}
      <div className="flex items-center justify-between gap-2 px-4 min-h-[48px] py-1.5 border-b border-current/10 shrink-0 flex-wrap">
        <div className="flex items-center gap-2 text-[12px] opacity-80">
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
        </div>

        <div className="flex items-center gap-2 flex-wrap">
          {/* Web Speech Read Aloud (TTS) */}
          {ttsSupported && (
            <div className="flex items-center gap-0.5 border border-current/15 rounded-lg px-1 py-0.5 text-[11px]">
              <button
                type="button"
                onClick={startOrToggleTts}
                aria-label={ttsState === 'playing' ? t('media.pause') : t('media.play')}
                title={ttsState === 'playing' ? t('media.pause') : t('media.play')}
                className="flex items-center gap-1 px-1.5 py-0.5 rounded hover:bg-current/10"
              >
                {ttsState === 'playing' ? (
                  <Pause className="w-3.5 h-3.5 text-amber-500" />
                ) : (
                  <Play className="w-3.5 h-3.5 text-emerald-500" />
                )}
                <Volume2 className="w-3 h-3 opacity-75" />
              </button>
              {ttsState !== 'idle' && (
                <button
                  type="button"
                  onClick={stopTts}
                  aria-label={t('toolbar.stop')}
                  title={t('toolbar.stop')}
                  className="p-1 rounded hover:bg-current/10"
                >
                  <Square className="w-3 h-3" />
                </button>
              )}
              <button
                type="button"
                onClick={cycleTtsRate}
                aria-label={t('reader.ttsSpeed', { rate: ttsRate })}
                title={t('reader.ttsSpeed', { rate: ttsRate })}
                className="px-1.5 py-0.5 rounded hover:bg-current/10 font-mono text-[10px]"
              >
                {ttsRate}x
              </button>
            </div>
          )}

          {/* Font size */}
          <div className="flex items-center gap-1 border border-current/15 rounded-lg px-1 py-0.5">
            <button
              type="button"
              onClick={() => setFontSize((s) => Math.max(14, s - 2))}
              className="p-1 hover:opacity-75"
              aria-label={t('reader.decreaseFont')}
              title={t('reader.decreaseFont')}
            >
              <Minus className="w-3.5 h-3.5" />
            </button>
            <span className="text-[11px] font-mono w-6 text-center tabular-nums">{fontSize}</span>
            <button
              type="button"
              onClick={() => setFontSize((s) => Math.min(28, s + 2))}
              className="p-1 hover:opacity-75"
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
            className="flex items-center gap-1 px-2 py-1 rounded-lg border border-current/15 text-[11px] font-mono hover:bg-current/10"
          >
            <AlignJustify className="w-3 h-3" />
            {lineHeight.toFixed(1)}
          </button>

          {/* Column Width */}
          <div className="flex items-center rounded-lg border border-current/15 overflow-hidden text-[10px] font-semibold">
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
                  columnWidth === w.id ? 'bg-accent text-[var(--aether-accent-fg)]' : 'opacity-70 hover:opacity-100'
                }`}
              >
                {w.short}
              </button>
            ))}
          </div>

          {/* Font Family (Serif / Sans / Mono / Dyslexic) */}
          <div className="flex items-center rounded-lg border border-current/15 overflow-hidden text-[11px]">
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
                  fontFamily === f.id ? 'bg-accent text-[var(--aether-accent-fg)]' : 'opacity-75 hover:opacity-100'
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
                onClick={() => setTheme(th.id)}
                className={`w-5 h-5 rounded-full border ${
                  theme === th.id ? 'ring-2 ring-accent border-[var(--aether-text)]' : 'border-current/30'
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
            className="flex items-center gap-1 px-2.5 py-1 rounded-lg bg-current/10 hover:bg-current/20 text-[12px]"
          >
            <X className="w-3.5 h-3.5" />
            {t('common.exit')}
          </button>
        </div>
      </div>

      {/* Article Body (100% Safe Structured Block Renderer — Zero dangerouslySetInnerHTML) */}
      <article className="flex-1 overflow-y-auto px-6 py-10">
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
            <div className="text-sm opacity-65 mb-8 pb-4 border-b border-current/10">
              {[readerContent.byline, readerContent.siteName].filter(Boolean).join(' • ')}
            </div>
          )}

          <div className="space-y-4">
            {blocks.map((block, idx) => {
              switch (block.tag) {
                case 'h1':
                  return (
                    <h2 key={idx} className="text-2xl font-bold tracking-tight pt-4">
                      {block.text}
                    </h2>
                  );
                case 'h2':
                  return (
                    <h2 key={idx} className="text-xl font-bold tracking-tight pt-3">
                      {block.text}
                    </h2>
                  );
                case 'h3':
                  return (
                    <h3 key={idx} className="text-lg font-semibold pt-2">
                      {block.text}
                    </h3>
                  );
                case 'blockquote':
                  return (
                    <blockquote
                      key={idx}
                      className="pl-4 border-l-4 border-accent/60 italic opacity-85 my-4"
                    >
                      {block.text}
                    </blockquote>
                  );
                case 'pre':
                  return (
                    <pre
                      key={idx}
                      className={`p-3.5 rounded-xl border border-current/10 overflow-x-auto text-[0.85em] font-mono leading-snug ${
                        theme === 'dark' ? 'bg-white/5' : 'bg-black/5'
                      }`}
                    >
                      <code>{block.text}</code>
                    </pre>
                  );
                case 'li':
                  return (
                    <div key={idx} className="flex gap-2.5 pl-2">
                      <span className="opacity-60 select-none">•</span>
                      <span>{block.text}</span>
                    </div>
                  );
                default:
                  return <p key={idx}>{block.text}</p>;
              }
            })}
          </div>
        </div>
      </article>
    </div>
  );
};
