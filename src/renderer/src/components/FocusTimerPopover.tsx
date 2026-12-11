import React, { useEffect, useRef, useState } from 'react';
import {
  Bell,
  BellOff,
  CheckCircle2,
  Pause,
  Play,
  RotateCcw,
  Timer,
} from 'lucide-react';
import { useFocusTimer, useOverlay } from '../store/useBrowserStore';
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

function playFocusChime(): void {
  try {
    const AudioCtx =
      window.AudioContext ||
      (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!AudioCtx) return;
    const ctx = new AudioCtx();
    const now = ctx.currentTime;
    const playTone = (freq: number, startOffset: number, duration: number) => {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = 'sine';
      osc.frequency.setValueAtTime(freq, now + startOffset);
      gain.gain.setValueAtTime(0.001, now + startOffset);
      gain.gain.exponentialRampToValueAtTime(0.12, now + startOffset + 0.03);
      gain.gain.exponentialRampToValueAtTime(0.0001, now + startOffset + duration);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(now + startOffset);
      osc.stop(now + startOffset + duration + 0.02);
    };
    playTone(587.33, 0, 0.28);
    playTone(880.0, 0.16, 0.42);
    window.setTimeout(() => {
      void ctx.close().catch(() => {});
    }, 900);
  } catch {
    // Ignore audio context restriction errors
  }
}

export const FocusTimerPopover: React.FC = () => {
  const { activePopover, setActivePopover } = useOverlay();
  const { focusTimer, toggleFocusTimer, resetFocusTimer, setFocusTimerPreset } = useFocusTimer();
  const { t } = useI18n();

  const [customMinutes, setCustomMinutes] = useState(String(focusTimer.presetMinutes || 25));
  const [completedCount, setCompletedCount] = useState(() => loadNumber(POMODORO_COUNT_KEY, 0));
  const [chimeEnabled, setChimeEnabled] = useState(() => loadBool(CHIME_ENABLED_KEY, true));
  const wasRunningRef = useRef(focusTimer.running);
  const prevSecondsRef = useRef(focusTimer.secondsLeft);

  const isOpen = activePopover === 'focus-timer';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    ariaLabelButtonSelector(t('timer.title')),
    ariaLabelButtonSelector(t('toolbar.menu')),
    ariaLabelButtonSelector(t('controlCenter.title')),
  ]);

  useEffect(() => {
    setCustomMinutes(String(focusTimer.presetMinutes || 25));
  }, [focusTimer.presetMinutes]);

  // Detect session completion cleanly across renders
  useEffect(() => {
    const finished =
      (wasRunningRef.current || prevSecondsRef.current > 0) &&
      focusTimer.secondsLeft === 0 &&
      !focusTimer.running;
    wasRunningRef.current = focusTimer.running;
    prevSecondsRef.current = focusTimer.secondsLeft;

    if (finished) {
      setCompletedCount((c) => {
        const next = c + 1;
        try {
          localStorage.setItem(POMODORO_COUNT_KEY, String(next));
        } catch {
          // ignore
        }
        return next;
      });
      if (chimeEnabled) {
        playFocusChime();
      }
    }
  }, [focusTimer.running, focusTimer.secondsLeft, chimeEnabled]);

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
    const mins = Math.max(1, Math.min(180, Math.round(Number(customMinutes) || 25)));
    setCustomMinutes(String(mins));
    setFocusTimerPreset(mins);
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
        <div className="w-7 h-7 rounded-lg bg-accent-soft text-accent flex items-center justify-center">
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
          className={`btn-ghost w-7 h-7 ${chimeEnabled ? 'text-accent' : 'text-chrome-muted'}`}
        >
          {chimeEnabled ? <Bell className="w-3.5 h-3.5" /> : <BellOff className="w-3.5 h-3.5" />}
        </button>
      }
      footer={
        <div className="flex gap-2">
          <button
            type="button"
            onClick={toggleFocusTimer}
            className="aether-btn-primary flex-1 py-2 text-[12px]"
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
            className="aether-btn-secondary px-3 py-2"
          >
            <RotateCcw className="w-3.5 h-3.5 text-chrome-muted" />
          </button>
        </div>
      }
    >
      <div className="p-4 space-y-4">
        {/* Circular SVG Progress Ring + Countdown */}
        <div className="flex flex-col items-center justify-center gap-2.5">
          <div className="relative w-32 h-32 flex items-center justify-center">
            <svg className="w-32 h-32 -rotate-90" viewBox="0 0 120 120" aria-hidden="true">
              <circle
                cx="60"
                cy="60"
                r={radius}
                fill="none"
                stroke="var(--aether-elevated)"
                strokeWidth="6"
              />
              <circle
                cx="60"
                cy="60"
                r={radius}
                fill="none"
                stroke="var(--aether-accent)"
                strokeWidth="6"
                strokeLinecap="round"
                strokeDasharray={circumference}
                strokeDashoffset={strokeDashoffset}
                className="transition-[stroke-dashoffset] duration-300"
              />
            </svg>
            <div className="absolute inset-0 flex flex-col items-center justify-center">
              <span className="text-[26px] font-bold tracking-tight tabular-nums text-chrome leading-none">
                {formatCountdown(focusTimer.secondsLeft)}
              </span>
              <span className="text-[11px] text-chrome-muted tabular-nums mt-1">
                {focusTimer.presetMinutes} {t('common.min')}
              </span>
            </div>
          </div>

          <div className="aether-badge bg-chrome-bg border border-chrome text-chrome-secondary px-2.5 py-1">
            <CheckCircle2 className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />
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
              className={`py-1.5 px-1.5 rounded-xl border text-[11px] font-semibold transition-colors whitespace-nowrap ${
                focusTimer.presetMinutes === p.min
                  ? 'border-accent bg-accent-soft text-accent'
                  : 'border-chrome bg-chrome-bg text-chrome-secondary hover:text-chrome hover:border-chrome-strong'
              }`}
            >
              {p.label}
            </button>
          ))}
        </div>

        {/* Custom Minutes Input */}
        <form onSubmit={handleApplyCustom} className="space-y-1">
          <label className="aether-section-label block">{t('timer.customMinutes')}</label>
          <div className="flex items-center gap-1.5">
            <input
              type="number"
              min={1}
              max={180}
              aria-label={t('timer.customMinutes')}
              value={customMinutes}
              onChange={(e) => setCustomMinutes(e.target.value)}
              className="aether-input flex-1 min-w-0 h-8 px-2.5 text-[12px] tabular-nums"
            />
            <span className="text-[11px] text-chrome-muted shrink-0">{t('common.min')}</span>
            <button type="submit" className="aether-btn-secondary h-8 px-3 text-[11.5px] shrink-0">
              {t('common.go')}
            </button>
          </div>
        </form>
      </div>
    </AnchoredPopover>
  );
};
