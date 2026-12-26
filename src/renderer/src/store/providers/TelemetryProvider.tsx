import React, { useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import { detectBrowserLanguage } from '@shared/constants';
import type { SystemMetrics } from '@shared/types';
import type { BlockedRequestEvent, ShieldStats } from '@shared/security-types';
import { normalizeLang, translateCached } from '../../i18n/localeCache';
import { logIgnoredError } from '../../utils/logIgnoredError';
import type { LanguageCode } from '../../i18n/types';
import {
  DEFAULT_SHIELD_STATS,
  FocusTimerContext,
  MetricsContext,
  SettingsDispatchContext,
  ShieldStatsContext,
  StatusBarContext,
  TelemetryDispatchContext,
  ToastActionsContext,
  ToastListContext,
  useApi,
} from '../contexts';
import type {
  FocusTimerContextValue,
  FocusTimerState,
  MetricsContextValue,
  ShieldStatsContextValue,
  StatusBarContextValue,
  TelemetryInternalDispatch,
  ToastActionsContextValue,
  ToastItem,
  ToastListContextValue,
  ToastTone,
} from '../types';

const POMODORO_COUNT_KEY = 'aether.focusTimer.completedCount';
const CHIME_ENABLED_KEY = 'aether.focusTimer.chimeEnabled';

function playFocusChime(
  onRegisterTimer?: (timer: ReturnType<typeof setTimeout>, close: () => void) => () => void
): void {
  try {
    if (typeof window === 'undefined') return;
    const AudioCtx = window.AudioContext || window.webkitAudioContext;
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
    const closeCtx = () => {
      void ctx.close().catch((err) => {
        logIgnoredError('TelemetryProvider.closeAudioCtx', err);
      });
    };
    let unregister: (() => void) | undefined;
    const timer = window.setTimeout(() => {
      unregister?.();
      closeCtx();
    }, 900);
    unregister = onRegisterTimer?.(timer, closeCtx);
  } catch (err) {
    logIgnoredError('TelemetryProvider.playFocusChime', err);
  }
}

export const TelemetryProvider: React.FC<{
  api?: AetherAPI;
  toastRef?: React.MutableRefObject<(msg: string, tone?: ToastTone) => void>;
  children: React.ReactNode;
}> = ({ api: apiProp, toastRef, children }) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const settingsDispatch = useContext(SettingsDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang(detectBrowserLanguage()));
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;
  const [metrics, setMetrics] = useState<SystemMetrics | null>(null);
  const [shieldStats, setShieldStats] = useState<ShieldStats>(DEFAULT_SHIELD_STATS);
  const [recentBlocked, setRecentBlocked] = useState<BlockedRequestEvent[]>([]);
  const [statusBarText, setStatusBarText] = useState('');
  const [focusTimer, setFocusTimer] = useState<FocusTimerState>({
    running: false,
    secondsLeft: 25 * 60,
    presetMinutes: 25,
  });
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const toastsRef = useRef<ToastItem[]>(toasts);
  useLayoutEffect(() => {
    toastsRef.current = toasts;
  }, [toasts]);
  const toastSeqRef = useRef(0);
  const toastTimersRef = useRef<Map<number, ReturnType<typeof setTimeout>>>(new Map());
  const chimeCleanupsRef = useRef<Set<() => void>>(new Set());
  const shieldStatsPushedSeqRef = useRef(0);

  const dismissToast = useCallback((id: number) => {
    const timer = toastTimersRef.current.get(id);
    if (timer !== undefined) {
      clearTimeout(timer);
      toastTimersRef.current.delete(id);
    }
    setToasts((prev) => {
      const next = prev.filter((t) => t.id !== id);
      toastsRef.current = next;
      return next;
    });
  }, []);

  const showToast = useCallback((msg: string, tone: ToastTone = 'info') => {
    const current = toastsRef.current;
    if (current.some((item) => item.message === msg && item.tone === tone)) {
      return;
    }
    const overflowCount = Math.max(0, current.length - 2);
    for (let i = 0; i < overflowCount; i++) {
      const evicted = current[i];
      if (evicted) {
        const oldTimer = toastTimersRef.current.get(evicted.id);
        if (oldTimer !== undefined) {
          clearTimeout(oldTimer);
          toastTimersRef.current.delete(evicted.id);
        }
      }
    }
    const id = ++toastSeqRef.current;
    const nextToasts = [...current.slice(-2), { id, message: msg, tone }];
    toastsRef.current = nextToasts;
    setToasts(nextToasts);
    const timer = setTimeout(() => {
      toastTimersRef.current.delete(id);
      setToasts((prev) => {
        const next = prev.filter((t) => t.id !== id);
        toastsRef.current = next;
        return next;
      });
    }, 2200);
    toastTimersRef.current.set(id, timer);
  }, []);

  useLayoutEffect(() => {
    if (toastRef) {
      toastRef.current = showToast;
    }
  }, [toastRef, showToast]);

  useEffect(() => {
    const timers = toastTimersRef.current;
    const chimeCleanups = chimeCleanupsRef.current;
    return () => {
      for (const timer of timers.values()) {
        clearTimeout(timer);
      }
      timers.clear();
      for (const cleanup of Array.from(chimeCleanups)) {
        cleanup();
      }
      chimeCleanups.clear();
    };
  }, []);

  useEffect(() => {
    const unsubs = [
      api.on.metricsUpdated((m) => {
        setMetrics(m);
      }),
      api.on.shieldStatsUpdated((s) => {
        shieldStatsPushedSeqRef.current += 1;
        setShieldStats(s);
      }),
      api.on.shieldBlockedRequest((ev) => {
        setRecentBlocked((prev) => [ev, ...prev].slice(0, 20));
      }),
      api.on.statusBarText((payload) => setStatusBarText(payload?.text ?? '')),
    ];
    return () => unsubs.forEach((u) => u());
  }, [api]);

  // Focus timer tick (ONLY runs when active — 0% CPU when paused/idle)
  const wasFocusRunningRef = useRef(false);
  useEffect(() => {
    if (!focusTimer.running) return;
    const id = setInterval(() => {
      setFocusTimer((prev) => {
        if (!prev.running) return prev;
        if (prev.secondsLeft <= 1) {
          return { ...prev, running: false, secondsLeft: 0 };
        }
        return { ...prev, secondsLeft: prev.secondsLeft - 1 };
      });
    }, 1000);
    return () => clearInterval(id);
  }, [focusTimer.running]);

  useEffect(() => {
    if (wasFocusRunningRef.current && !focusTimer.running && focusTimer.secondsLeft === 0) {
      showToast(translateCached(langRef.current, 'timer.done'), 'success');
      let nextCount = 1;
      try {
        if (typeof localStorage !== 'undefined') {
          const raw = Number(localStorage.getItem(POMODORO_COUNT_KEY));
          const current = Number.isFinite(raw) && raw >= 0 ? Math.floor(raw) : 0;
          nextCount = current + 1;
          localStorage.setItem(POMODORO_COUNT_KEY, String(nextCount));
          if (localStorage.getItem(CHIME_ENABLED_KEY) !== 'false') {
            playFocusChime((timer, closeCtx) => {
              const cleanup = () => {
                clearTimeout(timer);
                chimeCleanupsRef.current.delete(cleanup);
                closeCtx();
              };
              const unregister = () => {
                chimeCleanupsRef.current.delete(cleanup);
              };
              chimeCleanupsRef.current.add(cleanup);
              return unregister;
            });
          }
        }
      } catch (err) {
        logIgnoredError('TelemetryProvider.persistFocusCount', err);
      }
      if (typeof window !== 'undefined') {
        window.dispatchEvent(
          new CustomEvent('aether:focus-timer-completed', { detail: { count: nextCount } })
        );
      }
    }
    wasFocusRunningRef.current = focusTimer.running;
  }, [focusTimer.running, focusTimer.secondsLeft, showToast]);

  const toggleFocusTimer = useCallback(() => {
    setFocusTimer((prev) => ({
      ...prev,
      secondsLeft: prev.secondsLeft === 0 ? prev.presetMinutes * 60 : prev.secondsLeft,
      running: !prev.running,
    }));
  }, []);

  const resetFocusTimer = useCallback(() => {
    setFocusTimer((prev) => ({
      ...prev,
      running: false,
      secondsLeft: prev.presetMinutes * 60,
    }));
  }, []);

  const setFocusTimerPreset = useCallback((minutes: number) => {
    const safeMinutes = Number.isFinite(minutes) ? Math.max(1, Math.round(minutes)) : 1;
    setFocusTimer({ running: false, presetMinutes: safeMinutes, secondsLeft: safeMinutes * 60 });
  }, []);

  const dispatch = useMemo<TelemetryInternalDispatch>(
    () => ({
      setMetrics,
      setShieldStats,
      setStatusBarText,
      showToast,
      shieldStatsPushedSeqRef,
    }),
    [showToast]
  );

  const metricsValue = useMemo<MetricsContextValue>(() => ({ metrics }), [metrics]);
  const shieldStatsValue = useMemo<ShieldStatsContextValue>(
    () => ({ shieldStats, recentBlocked }),
    [shieldStats, recentBlocked]
  );
  const toastActionsValue = useMemo<ToastActionsContextValue>(
    () => ({ showToast, dismissToast }),
    [showToast, dismissToast]
  );
  const toastListValue = useMemo<ToastListContextValue>(() => ({ toasts }), [toasts]);
  const focusTimerValue = useMemo<FocusTimerContextValue>(
    () => ({ focusTimer, toggleFocusTimer, resetFocusTimer, setFocusTimerPreset }),
    [focusTimer, toggleFocusTimer, resetFocusTimer, setFocusTimerPreset]
  );
  const statusBarValue = useMemo<StatusBarContextValue>(
    () => ({ statusBarText }),
    [statusBarText]
  );

  return (
    <TelemetryDispatchContext.Provider value={dispatch}>
      <ToastActionsContext.Provider value={toastActionsValue}>
        <ToastListContext.Provider value={toastListValue}>
          <StatusBarContext.Provider value={statusBarValue}>
            <FocusTimerContext.Provider value={focusTimerValue}>
              <MetricsContext.Provider value={metricsValue}>
                <ShieldStatsContext.Provider value={shieldStatsValue}>
                  {children}
                </ShieldStatsContext.Provider>
              </MetricsContext.Provider>
            </FocusTimerContext.Provider>
          </StatusBarContext.Provider>
        </ToastListContext.Provider>
      </ToastActionsContext.Provider>
    </TelemetryDispatchContext.Provider>
  );
};
