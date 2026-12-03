import React, { useRef } from 'react';
import { Pause, Play, RotateCcw, Timer, X } from 'lucide-react';
import { useFocusTimer, useOverlay } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { formatCountdown } from '../utils/format';

export const FocusTimerPopover: React.FC = () => {
  const { activePopover, setActivePopover } = useOverlay();
  const { focusTimer, toggleFocusTimer, resetFocusTimer, setFocusTimerPreset } = useFocusTimer();
  const { t } = useI18n();
  const dialogRef = useRef<HTMLDivElement>(null);

  useFocusTrap(activePopover === 'focus-timer', dialogRef, {
    onEscape: () => setActivePopover('none'),
  });

  if (activePopover !== 'focus-timer') return null;

  const presets = [
    { min: 25, label: t('timer.focus25') },
    { min: 5, label: t('timer.break5') },
    { min: 50, label: t('timer.deep50') },
  ];

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('timer.title')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover fixed top-[calc(var(--aether-chrome-top)+2px)] right-2 sm:right-12 w-72 max-w-[calc(100vw-16px)] rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-4"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Timer className="w-4 h-4 text-accent" />
            <span className="text-[14px] font-semibold">{t('timer.title')}</span>
          </div>
          <button
            type="button"
            aria-label={t('common.close')}
            onClick={() => setActivePopover('none')}
            className="btn-ghost w-7 h-7"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>

        {/* Countdown Display */}
        <div className="text-center py-2">
          <div className="text-4xl font-light tracking-tight tabular-nums text-chrome">
            {formatCountdown(focusTimer.secondsLeft)}
          </div>
        </div>

        {/* Presets */}
        <div className="grid grid-cols-3 gap-1.5">
          {presets.map((p) => (
            <button
              key={p.min}
              type="button"
              onClick={() => setFocusTimerPreset(p.min)}
              className={`py-1.5 px-2 rounded-xl border text-[11px] font-medium transition-colors ${
                focusTimer.presetMinutes === p.min
                  ? 'border-accent bg-accent-soft text-accent'
                  : 'border-chrome bg-chrome-bg text-chrome-muted hover:text-chrome'
              }`}
            >
              {p.label}
            </button>
          ))}
        </div>

        {/* Controls */}
        <div className="flex gap-2">
          <button
            type="button"
            onClick={toggleFocusTimer}
            className="flex-1 flex items-center justify-center gap-1.5 py-2 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90 active:scale-[0.98]"
          >
            {focusTimer.running ? (
              <>
                <Pause className="w-3.5 h-3.5" /> {t('timer.pause')}
              </>
            ) : (
              <>
                <Play className="w-3.5 h-3.5" /> {t('timer.start')}
              </>
            )}
          </button>
          <button
            type="button"
            onClick={resetFocusTimer}
            aria-label={t('common.reset')}
            title={t('common.reset')}
            className="px-3 py-2 rounded-xl bg-chrome-elevated border border-chrome hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
          >
            <RotateCcw className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>
    </div>
  );
};
