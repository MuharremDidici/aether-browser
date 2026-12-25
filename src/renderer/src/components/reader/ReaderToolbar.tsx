import React from 'react';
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
import { useI18n } from '../../i18n';
import type { ColumnWidth, ReaderFont, ReaderTheme } from './readerTypes';

export const ReaderToolbar: React.FC<{
  readingTimeMinutes: number;
  wordCount: number;
  readProgress: number;
  ttsSupported: boolean;
  ttsState: 'idle' | 'playing' | 'paused';
  ttsRate: number;
  fontSize: number;
  lineHeight: number;
  columnWidth: ColumnWidth;
  fontFamily: ReaderFont;
  theme: ReaderTheme;
  onToggleTts: () => void;
  onStopTts: () => void;
  onCycleTtsRate: () => void;
  onDecreaseFont: () => void;
  onIncreaseFont: () => void;
  onCycleLineHeight: () => void;
  onChangeColumnWidth: (width: ColumnWidth) => void;
  onChangeFontFamily: (font: ReaderFont) => void;
  onSelectTheme: (theme: ReaderTheme) => void;
  onExit: () => void;
}> = ({
  readingTimeMinutes,
  wordCount,
  readProgress,
  ttsSupported,
  ttsState,
  ttsRate,
  fontSize,
  lineHeight,
  columnWidth,
  fontFamily,
  theme,
  onToggleTts,
  onStopTts,
  onCycleTtsRate,
  onDecreaseFont,
  onIncreaseFont,
  onCycleLineHeight,
  onChangeColumnWidth,
  onChangeFontFamily,
  onSelectTheme,
  onExit,
}) => {
  const { t } = useI18n();

  return (
    <div className="flex items-center justify-between gap-2 px-4 min-h-[52px] py-2 border-b border-[var(--reader-border)] shrink-0 flex-wrap">
      <div className="flex items-center gap-2 text-caption opacity-85">
        <BookOpen className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
        <span className="font-semibold">{t('reader.title')}</span>
        {readingTimeMinutes > 0 && (
          <span>
            • {readingTimeMinutes} {t('reader.minRead')}
          </span>
        )}
        {wordCount > 0 && (
          <span>
            • {wordCount} {t('reader.words')}
          </span>
        )}
        <span className="font-mono text-micro opacity-75 tabular-nums">
          • {t('reader.progress', { percent: readProgress })}
        </span>
      </div>

      <div className="flex items-center gap-2 flex-wrap">
        {/* Web Speech Read Aloud (TTS) */}
        {ttsSupported && (
          <div className="flex items-center gap-0.5 rounded-ae-lg bg-[var(--reader-pill)] px-1.5 py-0.5 text-micro">
            <button
              type="button"
              onClick={onToggleTts}
              aria-label={ttsState === 'playing' ? t('media.pause') : t('media.play')}
              title={ttsState === 'playing' ? t('media.pause') : t('media.play')}
              className="flex items-center gap-1 min-w-6 min-h-6 px-1.5 py-0.5 rounded-ae-md hover:bg-[var(--reader-hover)]"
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
                onClick={onStopTts}
                aria-label={t('toolbar.stop')}
                title={t('toolbar.stop')}
                className="min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-md hover:bg-[var(--reader-hover)]"
              >
                <Square className="w-3 h-3" />
              </button>
            )}
            <button
              type="button"
              onClick={onCycleTtsRate}
              aria-label={t('reader.ttsSpeed', { rate: ttsRate })}
              title={t('reader.ttsSpeed', { rate: ttsRate })}
              className="min-w-6 min-h-6 inline-flex items-center justify-center px-1.5 py-0.5 rounded-ae-md hover:bg-[var(--reader-hover)] font-mono text-micro"
            >
              {ttsRate}x
            </button>
          </div>
        )}

        {/* Font size */}
        <div className="flex items-center gap-1 rounded-ae-lg bg-[var(--reader-pill)] px-1.5 py-0.5">
          <button
            type="button"
            onClick={onDecreaseFont}
            className="min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-md hover:bg-[var(--reader-hover)]"
            aria-label={t('reader.decreaseFont')}
            title={t('reader.decreaseFont')}
          >
            <Minus className="w-3.5 h-3.5" />
          </button>
          <span className="text-micro font-mono w-6 text-center tabular-nums">{fontSize}</span>
          <button
            type="button"
            onClick={onIncreaseFont}
            className="min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-md hover:bg-[var(--reader-hover)]"
            aria-label={t('reader.increaseFont')}
            title={t('reader.increaseFont')}
          >
            <Plus className="w-3.5 h-3.5" />
          </button>
        </div>

        {/* Line Height Cycle */}
        <button
          type="button"
          onClick={onCycleLineHeight}
          aria-label={t('reader.lineHeight')}
          title={t('reader.lineHeight')}
          className="flex items-center gap-1 px-2.5 py-1 rounded-ae-lg bg-[var(--reader-pill)] text-micro font-mono hover:bg-[var(--reader-hover)]"
        >
          <AlignJustify className="w-3 h-3" />
          {lineHeight.toFixed(1)}
        </button>

        {/* Column Width */}
        <div className="flex items-center rounded-ae-lg bg-[var(--reader-pill)] p-0.5 text-micro font-semibold">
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
              onClick={() => onChangeColumnWidth(w.id)}
              className={`px-2 py-0.5 rounded-ae-md uppercase ${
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
        <div className="flex items-center rounded-ae-lg bg-[var(--reader-pill)] p-0.5 text-micro">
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
              onClick={() => onChangeFontFamily(f.id)}
              className={`px-2 py-0.5 rounded-ae-md ${
                fontFamily === f.id
                  ? 'bg-accent text-[var(--aether-accent-fg)] font-semibold'
                  : 'opacity-80 hover:opacity-100 hover:bg-[var(--reader-hover)]'
              }`}
            >
              {f.label}
            </button>
          ))}
        </div>

        {/* Theme */}
        <div className="flex items-center gap-1.5 px-1">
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
              onClick={() => onSelectTheme(th.id)}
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
          onClick={onExit}
          className="flex items-center gap-1 px-2.5 py-1 rounded-ae-lg bg-[var(--reader-pill)] hover:bg-[var(--reader-hover)] text-caption font-medium"
        >
          <X className="w-3.5 h-3.5" />
          {t('common.exit')}
        </button>
      </div>
    </div>
  );
};
