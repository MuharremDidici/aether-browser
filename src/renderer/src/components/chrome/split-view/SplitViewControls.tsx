import React from 'react';
import {
  Bot,
  Columns2,
  Columns3,
  Grid2x2,
  LayoutGrid,
  Rows2,
  Rows3,
  X,
} from 'lucide-react';
import type { SplitLayoutPreset } from '@shared/types';

export interface SplitLayoutMeta {
  id: SplitLayoutPreset;
  paneCount: number;
  labelKey: string;
  icon: React.ReactNode;
}

export const SPLIT_LAYOUT_PRESETS: ReadonlyArray<SplitLayoutMeta> = [
  { id: 'cols-2', paneCount: 2, labelKey: 'split.layoutCols2', icon: <Columns2 className="w-3 h-3" strokeWidth={1.75} /> },
  { id: 'rows-2', paneCount: 2, labelKey: 'split.layoutRows2', icon: <Rows2 className="w-3 h-3" strokeWidth={1.75} /> },
  { id: 'cols-3', paneCount: 3, labelKey: 'split.layoutCols3', icon: <Columns3 className="w-3 h-3" strokeWidth={1.75} /> },
  { id: 'rows-3', paneCount: 3, labelKey: 'split.layoutRows3', icon: <Rows3 className="w-3 h-3" strokeWidth={1.75} /> },
  { id: 'main-left-3', paneCount: 3, labelKey: 'split.layoutMainLeft3', icon: <LayoutGrid className="w-3 h-3" strokeWidth={1.75} /> },
  { id: 'main-top-3', paneCount: 3, labelKey: 'split.layoutMainTop3', icon: <LayoutGrid className="w-3 h-3" strokeWidth={1.75} /> },
  { id: 'grid-4', paneCount: 4, labelKey: 'split.layoutGrid4', icon: <Grid2x2 className="w-3 h-3" strokeWidth={1.75} /> },
];

export function getRequiredPaneCount(layout: SplitLayoutPreset): number {
  switch (layout) {
    case 'grid-4':
      return 4;
    case 'cols-3':
    case 'rows-3':
    case 'main-left-3':
    case 'main-top-3':
      return 3;
    case 'cols-2':
    case 'rows-2':
    default:
      return 2;
  }
}

export const SplitViewRightControls: React.FC<{
  aiAllowed: boolean;
  hasProtectedPane: boolean;
  synthesizeDescId: string;
  availablePresets: ReadonlyArray<SplitLayoutMeta>;
  currentLayout: SplitLayoutPreset;
  ratio: number;
  focusInsetClass: string;
  onSynthesize: () => void;
  onSelectLayout: (preset: SplitLayoutPreset) => void;
  onSelectRatio: (ratio: number) => void;
  onExit: () => void;
  t: (key: string) => string;
}> = ({
  aiAllowed,
  hasProtectedPane,
  synthesizeDescId,
  availablePresets,
  currentLayout,
  ratio,
  focusInsetClass,
  onSynthesize,
  onSelectLayout,
  onSelectRatio,
  onExit,
  t,
}) => (
  <div className="flex items-center gap-1.5 shrink-0">
    {aiAllowed && (
      <>
        <button
          type="button"
          disabled={hasProtectedPane}
          aria-disabled={hasProtectedPane}
          aria-describedby={hasProtectedPane ? synthesizeDescId : undefined}
          onClick={onSynthesize}
          title={
            hasProtectedPane
              ? t('split.synthesizeDisabledPrivate')
              : t('palette.aiSynthesizeSplit')
          }
          className={`inline-flex items-center gap-1 min-h-6 px-2.5 py-0.5 rounded-full bg-tonal-teal-soft text-tonal-on-teal-soft text-micro font-semibold transition-opacity shrink-0 ${focusInsetClass} ${
            hasProtectedPane ? 'opacity-40 cursor-not-allowed' : 'hover:opacity-90'
          }`}
        >
          <Bot className="w-3 h-3" strokeWidth={1.75} />
          <span className="hidden md:inline">{t('split.synthesize')}</span>
        </button>
        {hasProtectedPane && (
          <span id={synthesizeDescId} className="sr-only">
            {t('split.synthesizeDisabledPrivate')}
          </span>
        )}
      </>
    )}

    <div
      role="group"
      aria-label={t('split.cycleLayout')}
      className="inline-flex items-center rounded-full bg-tonal-surface-lowest border border-chrome p-0.5 gap-0.5"
    >
      {availablePresets.map((preset) => {
        const selected = currentLayout === preset.id;
        return (
          <button
            key={preset.id}
            type="button"
            aria-label={t(preset.labelKey)}
            aria-pressed={selected}
            title={t(preset.labelKey)}
            onClick={() => onSelectLayout(preset.id)}
            className={`w-6 h-6 min-w-6 min-h-6 rounded-full inline-flex items-center justify-center transition-colors ${focusInsetClass} ${
              selected
                ? 'bg-accent-soft text-accent font-semibold'
                : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
            }`}
          >
            {preset.icon}
          </button>
        );
      })}
    </div>

    <span className="hidden lg:inline text-caption text-chrome-muted me-0.5">{t('split.ratio')}</span>
    <div
      role="group"
      aria-label={t('split.ratio')}
      className="inline-flex items-center rounded-full bg-tonal-surface-lowest border border-chrome p-0.5"
    >
      {[0.35, 0.5, 0.65].map((r) => (
        <button
          key={r}
          type="button"
          aria-pressed={Math.abs(ratio - r) < 0.05}
          onClick={() => onSelectRatio(r)}
          className={`min-h-6 min-w-6 px-1.5 sm:px-2 py-0.5 rounded-full text-micro tabular-nums transition-colors ${focusInsetClass} ${
            Math.abs(ratio - r) < 0.05
              ? 'bg-accent-soft text-accent font-semibold'
              : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
          }`}
        >
          {Math.round(r * 100)}/{Math.round((1 - r) * 100)}
        </button>
      ))}
    </div>
    <button
      type="button"
      aria-label={t('split.exit')}
      title={t('split.exit')}
      onClick={onExit}
      className={`inline-flex items-center gap-1 min-w-6 min-h-6 px-2 py-1 rounded-full hover:bg-[var(--aether-danger-bg)] text-chrome-secondary hover:text-[var(--aether-danger-fg)] transition-colors ${focusInsetClass}`}
    >
      <X className="w-3.5 h-3.5" strokeWidth={1.75} />
      <span className="hidden sm:inline font-medium">{t('split.exit')}</span>
    </button>
  </div>
);
