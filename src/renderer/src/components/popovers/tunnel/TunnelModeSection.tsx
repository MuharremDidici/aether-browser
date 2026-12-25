import React from 'react';
import { AlertTriangle, Globe, RefreshCw, ShieldOff, Waypoints, Zap } from 'lucide-react';
import type { TunnelMode } from '@shared/security-types';
import type { TunnelTranslateFn } from './types';

interface TunnelModeSectionProps {
  currentMode: TunnelMode;
  isError: boolean;
  isTor: boolean;
  sanitizedLastError: string;
  switchingMode: TunnelMode | null;
  onSelectMode: (mode: TunnelMode) => void;
  t: TunnelTranslateFn;
}

export const TunnelModeSection: React.FC<TunnelModeSectionProps> = ({
  currentMode,
  isError,
  isTor,
  sanitizedLastError,
  switchingMode,
  onSelectMode,
  t,
}) => {
  const modeCards: Array<{
    mode: TunnelMode;
    title: string;
    desc: string;
    badge?: string;
    icon: React.ReactNode;
    activeClass: string;
  }> = [
    {
      mode: 'off',
      title: t('tunnel.modeOff'),
      desc: t('tunnel.modeOffDesc'),
      icon: <ShieldOff className="w-4 h-4 text-chrome-muted" />,
      activeClass: 'bg-[var(--aether-tonal-surface-high)] ring-1 ring-[var(--aether-border-strong)]',
    },
    {
      mode: 'doh',
      title: t('tunnel.modeDoh'),
      desc: t('tunnel.modeDohDesc'),
      icon: <Globe className="w-4 h-4 text-[var(--aether-tonal-indigo)]" />,
      activeClass:
        'bg-tonal-tile ring-1 ring-[color-mix(in_srgb,var(--aether-tonal-indigo)_50%,transparent)]',
    },
    {
      mode: 'fast-dpi',
      title: t('tunnel.modeFastDpi'),
      desc: t('tunnel.modeFastDpiDesc'),
      badge: t('tunnel.recommendedBadge'),
      icon: <Zap className="w-4 h-4 text-[var(--aether-tonal-teal)]" />,
      activeClass:
        'bg-[color-mix(in_srgb,var(--aether-tonal-teal-soft)_35%,transparent)] ring-1 ring-[color-mix(in_srgb,var(--aether-tonal-teal)_50%,transparent)]',
    },
    {
      mode: 'tor',
      title: t('tunnel.modeTor'),
      desc: t('tunnel.modeTorDesc'),
      icon: <Waypoints className="w-4 h-4 text-[var(--aether-tonal-indigo)]" />,
      activeClass:
        'bg-tonal-tile ring-1 ring-[color-mix(in_srgb,var(--aether-tonal-indigo)_50%,transparent)]',
    },
  ];

  const hasSelected = modeCards.some((c) => c.mode === currentMode);

  return (
    <>
      {isError && sanitizedLastError && (
        <div className="p-3 rounded-ae-lg bg-[var(--aether-danger-bg)] text-micro text-[var(--aether-danger-fg)] space-y-2 shadow-ae-rest">
          <div className="flex items-start gap-2">
            <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
            <span className="break-words leading-snug">{sanitizedLastError}</span>
          </div>
          {isTor && (
            <button
              type="button"
              disabled={switchingMode !== null}
              onClick={() => onSelectMode('tor')}
              className="w-full inline-flex items-center justify-center gap-1.5 py-1.5 px-2.5 rounded-ae-md bg-tonal-tile text-[var(--aether-danger-fg)] text-micro font-semibold shadow-ae-rest hover:opacity-90 disabled:opacity-50"
            >
              <RefreshCw className={`w-3 h-3 ${switchingMode === 'tor' ? 'animate-spin motion-reduce:animate-none' : ''}`} />
              {t('tunnel.torRetry')}
            </button>
          )}
        </div>
      )}

      <div
        className="space-y-1.5"
        role="radiogroup"
        aria-label={t('tunnel.title')}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing || e.key === 'Process') return;
          if (
            e.key !== 'ArrowDown' &&
            e.key !== 'ArrowRight' &&
            e.key !== 'ArrowUp' &&
            e.key !== 'ArrowLeft' &&
            e.key !== 'Home' &&
            e.key !== 'End'
          ) {
            return;
          }
          const radios = Array.from(
            e.currentTarget.querySelectorAll<HTMLButtonElement>('[role="radio"]:not([disabled])')
          );
          if (radios.length === 0) return;
          const currentEl = (e.target as HTMLElement | null)?.closest<HTMLButtonElement>('[role="radio"]');
          const currentIdx = currentEl ? radios.indexOf(currentEl) : -1;
          const isRtl =
            typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
          const nextKey = isRtl ? 'ArrowLeft' : 'ArrowRight';
          const prevKey = isRtl ? 'ArrowRight' : 'ArrowLeft';
          e.preventDefault();
          let nextIdx = 0;
          if (e.key === 'ArrowDown' || e.key === nextKey) {
            nextIdx = currentIdx >= 0 ? (currentIdx + 1) % radios.length : 0;
          } else if (e.key === 'ArrowUp' || e.key === prevKey) {
            nextIdx = currentIdx >= 0 ? (currentIdx - 1 + radios.length) % radios.length : radios.length - 1;
          } else if (e.key === 'Home') {
            nextIdx = 0;
          } else if (e.key === 'End') {
            nextIdx = radios.length - 1;
          }
          const nextBtn = radios[nextIdx];
          const nextMode = nextBtn?.dataset.tunnelMode as TunnelMode | undefined;
          nextBtn?.focus();
          if (nextMode && switchingMode === null) {
            onSelectMode(nextMode);
          }
        }}
      >
        {modeCards.map((card, cardIdx) => {
          const selected = currentMode === card.mode;
          const radioTabIndex = selected || (!hasSelected && cardIdx === 0) ? 0 : -1;
          return (
            <button
              key={card.mode}
              type="button"
              role="radio"
              data-tunnel-mode={card.mode}
              tabIndex={radioTabIndex}
              aria-checked={selected}
              disabled={switchingMode !== null}
              onClick={() => onSelectMode(card.mode)}
              className={`w-full flex items-center gap-2.5 px-3 py-2.5 rounded-ae-lg shadow-ae-rest text-start transition-colors disabled:opacity-60 ${
                selected
                  ? card.activeClass
                  : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)]'
              }`}
            >
              <span className="shrink-0">{card.icon}</span>
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-1.5 min-w-0">
                  <span className="text-caption font-semibold text-chrome truncate">
                    {card.title}
                  </span>
                  {card.badge && (
                    <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shrink-0">
                      {card.badge}
                    </span>
                  )}
                </div>
                <div className="text-micro text-chrome-muted truncate mt-0.5">
                  {card.desc}
                </div>
              </div>
              <span
                aria-hidden="true"
                className={`w-3.5 h-3.5 rounded-full border flex items-center justify-center shrink-0 ${
                  selected ? 'border-[var(--aether-tonal-indigo)]' : 'border-[var(--aether-border-strong)]'
                }`}
              >
                {selected && <span className="w-1.5 h-1.5 rounded-full bg-[var(--aether-tonal-indigo)]" />}
              </span>
            </button>
          );
        })}
      </div>
    </>
  );
};
