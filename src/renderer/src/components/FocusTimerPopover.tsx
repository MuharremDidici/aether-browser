import React, { useEffect, useState } from 'react';
import {
  Bell,
  BellOff,
  CheckCircle2,
  Pause,
  Play,
  RotateCcw,
  Timer,
} from 'lucide-react';
import { useFocusTimer, useOverlayCore } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { formatCountdown } from '../utils/format';
import { AnchoredPopover } from './AnchoredPopover';
import { ariaLabelButtonSelector, usePopoverAnchorRect } from './popovers/usePopoverAnchor';

const POMODORO_COUNT_KEY = 'aether.focusTimer.completedCount';
const CHIME_ENABLED_KEY = 'aether.focusTimer.chimeEnabled';

function loadNumber(key: string, fallback: number): number {
  try {
    const val = Number(localStorage.getItem(key));
    return Number.isFinite(val) && val >= 0 ? Math.floor(val) : fallback;
  } catch {
    return fallback;
  }
}

function loadBool(key: string, fallback: boolean): boolean {
  try {
    const raw = localStorage.getItem(key);
    if (raw === 'true') return true;
    if (raw === 'false') return false;
    return fallback;
  } catch {
    return fallback;
  }
}

export const FocusTimerPopover: React.FC = () => {
  const { activePopover, setActivePopover } = useOverlayCore();
  const { focusTimer, toggleFocusTimer, resetFocusTimer, setFocusTimerPreset } = useFocusTimer();
  const { t } = useI18n();

  const [customMinutes, setCustomMinutes] = useState(String(focusTimer.presetMinutes || 25));
  const [completedCount, setCompletedCount] = useState(() => loadNumber(POMODORO_COUNT_KEY, 0));
  const [chimeEnabled, setChimeEnabled] = useState(() => loadBool(CHIME_ENABLED_KEY, true));

  const isOpen = activePopover === 'focus-timer';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    ariaLabelButtonSelector(t('timer.title')),
    ariaLabelButtonSelector(t('toolbar.menu')),
    ariaLabelButtonSelector(t('controlCenter.title')),
  ]);

  useEffect(() => {
    setCustomMinutes(String(focusTimer.presetMinutes || 25));
  }, [focusTimer.presetMinutes]);

  // Stay synced with store-driven session completion count
  useEffect(() => {
    setCompletedCount(loadNumber(POMODORO_COUNT_KEY, 0));
    const onCompleted = (e: Event) => {
      const detail = (e as CustomEvent<{ count?: number }>).detail;
      if (typeof detail?.count === 'number' && Number.isFinite(detail.count)) {
        setCompletedCount(Math.max(0, Math.floor(detail.count)));
      } else {
        setCompletedCount(loadNumber(POMODORO_COUNT_KEY, 0));
      }
    };
    window.addEventListener('aether:focus-timer-completed', onCompleted);
    return () => {
      window.removeEventListener('aether:focus-timer-completed', onCompleted);
    };
  }, [isOpen]);

  useEffect(() => {
    try {
      localStorage.setItem(CHIME_ENABLED_KEY, String(chimeEnabled));
    } catch {
      // ignore
    }
  }, [chimeEnabled]);

  if (!isOpen) return null;

  const presets = [
    { min: 25, label: t('timer.focus25') },
    { min: 5, label: t('timer.break5') },
    { min: 50, label: t('timer.deep50') },
  ];

  const totalSeconds = Math.max(1, focusTimer.presetMinutes * 60);
  const progress = Math.max(0, Math.min(1, focusTimer.secondsLeft / totalSeconds));
  const radius = 52;
  const circumference = 2 * Math.PI * radius;
  const strokeDashoffset = circumference * (1 - progress);

  const handleApplyCustom = (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = customMinutes.trim();
    const parsed = trimmed === '' ? NaN : Number(trimmed);
    const clamped = Number.isFinite(parsed)
      ? Math.max(1, Math.min(180, Math.round(parsed)))
      : 25;
    setCustomMinutes(String(clamped));
    setFocusTimerPreset(clamped);
  };

  const chimeLabel = chimeEnabled ? t('timer.chimeOn') : t('timer.chimeOff');

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => setActivePopover('none')}
      ariaLabel={t('timer.title')}
      anchorRect={anchorRect}
      align="end"
      widthClassName="w-[348px] max-w-[calc(100vw-16px)]"
      closeLabel={t('common.close')}
      icon={
        <div className="w-7 h-7 rounded-[10px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
          <Timer className="w-3.5 h-3.5" />
        </div>
      }
      title={t('timer.title')}
      headerExtra={
        <button
          type="button"
          aria-label={chimeLabel}
          title={chimeLabel}
          aria-pressed={chimeEnabled}
          onClick={() => setChimeEnabled((v) => !v)}
          className={`btn-ghost w-7 h-7 rounded-[8px] ${chimeEnabled ? 'text-[var(--aether-tonal-teal)]' : 'text-chrome-muted'}`}
        >
          {chimeEnabled ? <Bell className="w-3.5 h-3.5" /> : <BellOff className="w-3.5 h-3.5" />}
        </button>
      }
      footer={
        <div className="flex gap-2">
          <button
            type="button"
            onClick={toggleFocusTimer}
            className="inline-flex items-center justify-center gap-1.5 flex-1 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95"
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
            className="aether-btn-secondary px-3 py-2 rounded-[12px]"
          >
            <RotateCcw className="w-3.5 h-3.5 text-chrome-muted" />
          </button>
        </div>
      }
    >
      <div className="p-3.5 space-y-3">
        {/* Circular SVG Progress Ring + Countdown */}
        <div className="flex flex-col items-center justify-center gap-2.5 py-4 px-3 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]">
          <div className="relative w-32 h-32 flex items-center justify-center">
            <svg className="w-32 h-32 -rotate-90" viewBox="0 0 120 120" aria-hidden="true">
              <circle
                cx="60"
                cy="60"
                r={radius}
                fill="none"
                stroke="var(--aether-tonal-surface-high)"
                strokeWidth="6"
              />
              <circle
                cx="60"
                cy="60"
                r={radius}
                fill="none"
                stroke="var(--aether-tonal-indigo)"
                strokeWidth="6"
                strokeLinecap="round"
                strokeDasharray={circumference}
                strokeDashoffset={strokeDashoffset}
                className="transition-[stroke-dashoffset] duration-300"
              />
            </svg>
            <div className="absolute inset-0 flex flex-col items-center justify-center">
              <span className="font-mono text-[26px] font-bold tracking-tight tabular-nums text-[var(--aether-tonal-indigo)] leading-none">
                {formatCountdown(focusTimer.secondsLeft)}
              </span>
              <span className="text-[11px] font-mono text-chrome-muted tabular-nums mt-1">
                {focusTimer.presetMinutes} {t('common.min')}
              </span>
            </div>
          </div>

          <div className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono tabular-nums px-2.5 py-1">
            <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
            <span>{t('timer.completedSessions', { count: completedCount })}</span>
          </div>
        </div>

        {/* Presets */}
        <div className="grid grid-cols-3 gap-1.5">
          {presets.map((p) => (
            <button
              key={p.min}
              type="button"
              aria-pressed={focusTimer.presetMinutes === p.min}
              onClick={() => {
                setCustomMinutes(String(p.min));
                setFocusTimerPreset(p.min);
              }}
              className={`min-w-0 truncate py-2 px-1.5 rounded-[12px] text-[11px] font-semibold shadow-[var(--aether-shadow-rest)] transition-colors ${
                focusTimer.presetMinutes === p.min
                  ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                  : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
              }`}
            >
              {p.label}
            </button>
          ))}
        </div>

        {/* Custom Minutes Input */}
        <form onSubmit={handleApplyCustom} className="p-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] space-y-1.5">
          <label className="aether-section-label block">{t('timer.customMinutes')}</label>
          <div className="flex items-center gap-1.5">
            <input
              type="number"
              min={1}
              max={180}
              aria-label={t('timer.customMinutes')}
              value={customMinutes}
              onChange={(e) => setCustomMinutes(e.target.value)}
              className="aether-input flex-1 min-w-0 h-8 px-2.5 text-[12px] font-mono tabular-nums"
            />
            <span className="text-[11px] text-chrome-muted shrink-0">{t('common.min')}</span>
            <button type="submit" className="aether-btn-secondary h-8 px-3 text-[11.5px] rounded-[10px] shrink-0">
              {t('common.go')}
            </button>
          </div>
        </form>
      </div>
    </AnchoredPopover>
  );
};
