import React from 'react';
import type { PaletteAction, PaletteFilterKind } from './types';

interface PaletteResultsProps {
  actions: PaletteAction[];
  selectedIdx: number;
  effectiveFilter: PaletteFilterKind;
  aiEnabled: boolean;
  commandPaletteLabel: string;
  itemRefs: React.MutableRefObject<(HTMLButtonElement | null)[]>;
  onSelectFilter: (filter: PaletteFilterKind) => void;
  onExecute: (action: PaletteAction) => void;
  onHover: (idx: number) => void;
  t: (key: string) => string;
}

export const PaletteResults: React.FC<PaletteResultsProps> = ({
  actions,
  selectedIdx,
  effectiveFilter,
  aiEnabled,
  commandPaletteLabel,
  itemRefs,
  onSelectFilter,
  onExecute,
  onHover,
  t,
}) => (
  <>
    <div
      role="tablist"
      aria-label={commandPaletteLabel}
      className="flex items-center gap-1.5 px-3.5 py-2 border-b border-chrome bg-[color-mix(in_srgb,var(--aether-tonal-surface)_55%,transparent)] overflow-x-auto"
    >
      {(
        [
          { id: 'all', label: t('palette.filterAll') },
          ...(aiEnabled ? [{ id: 'ai', label: t('palette.filterAi') }] : []),
          { id: 'tabs', label: t('palette.filterTabs') },
          { id: 'actions', label: t('palette.filterActions') },
        ] as Array<{ id: PaletteFilterKind; label: string }>
      ).map((chip) => {
        const isChipActive = effectiveFilter === chip.id;
        return (
          <button
            key={chip.id}
            type="button"
            role="tab"
            aria-selected={isChipActive}
            onClick={() => onSelectFilter(chip.id)}
            className={`px-2.5 py-1 rounded-full text-micro font-semibold transition-colors shrink-0 ${
              isChipActive
                ? 'bg-accent text-[var(--aether-accent-fg)]'
                : 'bg-[var(--aether-tonal-surface-lowest)] text-chrome-secondary hover:text-chrome border border-chrome'
            }`}
          >
            {chip.label}
          </button>
        );
      })}
    </div>

    <div
      id="aether-palette-listbox"
      role="listbox"
      aria-label={t('palette.resultsAria')}
      className="max-h-96 overflow-y-auto p-1.5 space-y-0.5 scroll-pb-2.5"
    >
      {actions.length === 0 ? (
        <div className="py-10 text-center text-chrome-muted text-body">
          {t('palette.empty')}
        </div>
      ) : (
        actions.map((action, idx) => {
          const prevCategory = idx > 0 ? actions[idx - 1]?.category : undefined;
          const showSectionHeader = action.category && action.category !== prevCategory;
          return (
            <React.Fragment key={action.id}>
              {showSectionHeader && (
                <div className="px-3 pt-2 pb-1 text-micro font-semibold text-chrome-muted">
                  {action.category}
                </div>
              )}
              <button
                id={`aether-palette-opt-${idx}`}
                ref={(el) => {
                  itemRefs.current[idx] = el;
                }}
                type="button"
                role="option"
                aria-selected={idx === selectedIdx}
                onClick={() => onExecute(action)}
                onMouseEnter={() => onHover(idx)}
                className={`w-full flex items-center gap-3 px-3 py-2 rounded-ae-lg text-start transition-colors ${
                  idx === selectedIdx
                    ? 'bg-accent-soft text-chrome'
                    : 'hover:bg-chrome-hover text-chrome'
                }`}
              >
                <span
                  className={`w-7 h-7 rounded-ae-md flex items-center justify-center border shrink-0 ${
                    idx === selectedIdx
                      ? 'bg-chrome-surface border-accent/40 text-accent'
                      : 'bg-chrome-bg border-chrome text-chrome-secondary'
                  }`}
                >
                  {action.icon}
                </span>
                <div className="flex-1 min-w-0">
                  <div className="text-body font-medium truncate">{action.label}</div>
                  {action.subtitle && (
                    <div className="text-micro text-chrome-muted truncate">{action.subtitle}</div>
                  )}
                </div>
                {action.category && action.category !== commandPaletteLabel && (
                  <span className="text-micro px-2 py-0.5 rounded-full bg-chrome-elevated border border-chrome text-chrome-muted shrink-0">
                    {action.category}
                  </span>
                )}
                {action.shortcut && (
                  <kbd className="aether-kbd shrink-0">{action.shortcut}</kbd>
                )}
              </button>
            </React.Fragment>
          );
        })
      )}
    </div>

    <div className="flex items-center justify-between gap-2 px-3.5 py-2 border-t border-chrome bg-[color-mix(in_srgb,var(--aether-tonal-surface)_45%,transparent)] text-micro text-chrome-muted">
      <div className="flex items-center gap-3">
        <span className="inline-flex items-center gap-1">
          <kbd className="aether-kbd">↑↓</kbd>
        </span>
        <span className="inline-flex items-center gap-1">
          <kbd className="aether-kbd">Enter</kbd>
          <span>{t('common.open')}</span>
        </span>
      </div>
      <span className="inline-flex items-center gap-1">
        <kbd className="aether-kbd">Esc</kbd>
      </span>
    </div>
  </>
);
