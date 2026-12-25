import React, { useCallback, useContext, useEffect, useRef, useState } from 'react';
import { Activity, Gauge, Leaf, Moon, RefreshCw, Zap } from 'lucide-react';
import { DEFAULT_RESOURCE_LIMITER } from '@shared/constants';
import type { EcoMode, ResourceLimiterConfig } from '@shared/types';
import { TelemetryDispatchContext } from '../../store/contexts';
import { useApi, useSettingsCore, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { useLatestRef } from '../../hooks/useLatestRef';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { ToggleSwitch } from '../ToggleSwitch';
import { PageHeader } from '../ui/PageHeader';
import { LiveMetricsSummary } from './performance/LiveMetricsSummary';
import { ResourceLimiterSection } from './performance/ResourceLimiterSection';
import { LiveTaskManager } from './performance/LiveTaskManager';

export const PerformancePage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const setMetrics = telemetryDispatch?.setMetrics;
  const { showToast } = useToast();
  const { t } = useI18n();

  useEffect(() => {
    let active = true;
    const getMetricsFn = api.performance?.getMetrics;
    if (typeof getMetricsFn !== 'function') return;
    void getMetricsFn()
      .then((m) => {
        if (active && m && typeof setMetrics === 'function') {
          setMetrics(m);
        }
      })
      .catch((err) => logIgnoredError('PerformancePage.getMetrics', err));
    return () => {
      active = false;
    };
  }, [api, setMetrics]);

  const remoteLimiter: ResourceLimiterConfig = settings.resourceLimiter ?? DEFAULT_RESOURCE_LIMITER;
  const remoteLimiterRef = useLatestRef(remoteLimiter);
  const [limiter, setLimiter] = useState<ResourceLimiterConfig>(remoteLimiter);
  const [trimming, setTrimming] = useState(false);

  const limiterTimerRef = useRef<number | null>(null);
  const pendingPatchRef = useRef<Partial<ResourceLimiterConfig>>({});
  const inFlightCountRef = useRef(0);
  const limiterReqSeqRef = useRef(0);

  useEffect(() => {
    if (Object.keys(pendingPatchRef.current).length === 0 && inFlightCountRef.current === 0) {
      setLimiter(settings.resourceLimiter ?? DEFAULT_RESOURCE_LIMITER);
    }
  }, [settings.resourceLimiter]);

  useEffect(() => {
    return () => {
      if (limiterTimerRef.current !== null) {
        window.clearTimeout(limiterTimerRef.current);
        limiterTimerRef.current = null;
      }
      const pending = pendingPatchRef.current;
      if (Object.keys(pending).length > 0) {
        pendingPatchRef.current = {};
        inFlightCountRef.current += 1;
        void api.performance
          .updateLimiter(pending)
          .catch((err) => logIgnoredError('PerformancePage.flushLimiter', err))
          .finally(() => {
            inFlightCountRef.current = Math.max(0, inFlightCountRef.current - 1);
          });
      }
    };
  }, [api]);

  const commitLimiter = useCallback(
    async (patch: Partial<ResourceLimiterConfig>) => {
      if (limiterTimerRef.current !== null) {
        window.clearTimeout(limiterTimerRef.current);
        limiterTimerRef.current = null;
      }
      const seq = ++limiterReqSeqRef.current;
      const mergedPatch = { ...pendingPatchRef.current, ...patch };
      pendingPatchRef.current = {};
      setLimiter((prev) => ({ ...prev, ...mergedPatch }));
      inFlightCountRef.current += 1;
      try {
        await api.performance.updateLimiter(mergedPatch);
      } catch (err) {
        if (limiterReqSeqRef.current === seq) {
          setLimiter(remoteLimiterRef.current);
        }
        showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
      } finally {
        inFlightCountRef.current = Math.max(0, inFlightCountRef.current - 1);
      }
    },
    [api, remoteLimiterRef, showToast, t]
  );

  const scheduleLimiterUpdate = useCallback(
    (patch: Partial<ResourceLimiterConfig>) => {
      const seq = ++limiterReqSeqRef.current;
      pendingPatchRef.current = { ...pendingPatchRef.current, ...patch };
      setLimiter((prev) => ({ ...prev, ...patch }));
      if (limiterTimerRef.current !== null) {
        window.clearTimeout(limiterTimerRef.current);
      }
      limiterTimerRef.current = window.setTimeout(() => {
        limiterTimerRef.current = null;
        const toSend = pendingPatchRef.current;
        pendingPatchRef.current = {};
        if (Object.keys(toSend).length === 0) return;
        inFlightCountRef.current += 1;
        api.performance
          .updateLimiter(toSend)
          .catch((err) => {
            if (limiterReqSeqRef.current === seq) {
              setLimiter(remoteLimiterRef.current);
            }
            showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
          })
          .finally(() => {
            inFlightCountRef.current = Math.max(0, inFlightCountRef.current - 1);
          });
      }, 150);
    },
    [api, remoteLimiterRef, showToast, t]
  );

  const runPerfIpc = useCallback(
    async (action: () => Promise<unknown>) => {
      try {
        await action();
      } catch (err) {
        showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
      }
    },
    [showToast, t]
  );

  const ecoModes: { mode: EcoMode; label: string; desc: string; icon: React.ReactNode }[] = [
    {
      mode: 'performance',
      label: t('eco.performance'),
      desc: t('eco.performanceDesc'),
      icon: <Gauge className="w-4 h-4 text-status-info-fg" />,
    },
    {
      mode: 'balanced',
      label: t('eco.balanced'),
      desc: t('eco.balancedDesc'),
      icon: <Activity className="w-4 h-4 text-accent" />,
    },
    {
      mode: 'eco',
      label: t('eco.eco'),
      desc: t('eco.ecoDesc'),
      icon: <Leaf className="w-4 h-4 text-status-success-fg" />,
    },
    {
      mode: 'ultra-eco',
      label: t('eco.ultraEco'),
      desc: t('eco.ultraEcoDesc'),
      icon: <Zap className="w-4 h-4 text-status-warning-fg" />,
    },
  ];

  const ecoModeLabelMap: Record<EcoMode, string> = {
    performance: t('eco.performance'),
    balanced: t('eco.balanced'),
    eco: t('eco.eco'),
    'ultra-eco': t('eco.ultraEco'),
  };

  const handleHibernateAll = async () => {
    try {
      const count = await api.tabs.hibernateInactive();
      showToast(`${t('tabs.hibernated')}: ${count}`, 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleTrimMemory = async () => {
    if (trimming) return;
    setTrimming(true);
    try {
      const res = await api.performance.trimMemory();
      const freed = Math.max(0, Math.round(res.freedMB ?? 0));
      showToast(t('limiter.memoryTrimmed', { mb: freed }), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setTrimming(false);
    }
  };

  const handleKillTabProcess = useCallback(
    async (tabId: string, title: string) => {
      try {
        const ok = await api.performance.killTab(tabId);
        if (ok) {
          showToast(`${t('limiter.killTab')}: ${title}`, 'info');
        } else {
          showToast(t('common.actionFailed'), 'error');
        }
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [api, showToast, t]
  );

  return (
    <div
      className={`h-full overflow-y-auto bg-tonal-surface-lowest text-chrome ${
        compact ? 'p-3' : 'p-4 sm:p-6'
      }`}
    >
      <div className={`${compact ? '' : 'max-w-[1280px] mx-auto'} space-y-4`}>
        {/* Header */}
        <PageHeader
          icon={<Activity className="w-4 h-4" />}
          title={t('perf.title')}
          subtitle={t('perf.subtitle')}
          compact={compact}
          actions={
            <>
              <button
                type="button"
                disabled={trimming}
                onClick={() => void handleTrimMemory()}
                className="flex items-center gap-1.5 px-3.5 py-2 rounded-ae-lg bg-tonal-surface-low hover:bg-tonal-surface text-caption font-semibold disabled:opacity-50 transition-colors"
              >
                <RefreshCw
                  className={`w-3.5 h-3.5 text-tonal-teal ${
                    trimming ? 'animate-spin motion-reduce:animate-none' : ''
                  }`}
                />
                {t('limiter.trimMemory')}
              </button>
              <button
                type="button"
                onClick={() => void handleHibernateAll()}
                className="flex items-center gap-1.5 px-3.5 py-2 rounded-ae-lg bg-tonal-indigo text-tonal-on-indigo text-caption font-semibold hover:opacity-95 transition-opacity"
              >
                <Moon className="w-3.5 h-3.5" />
                {t('eco.hibernateNow')}
              </button>
            </>
          }
        />

        <LiveMetricsSummary
          compact={compact}
          limiter={limiter}
          ecoModeLabel={ecoModeLabelMap[settings.eco.mode]}
          backgroundFrameRate={settings.eco.backgroundFrameRate}
        />

        <ResourceLimiterSection
          compact={compact}
          limiter={limiter}
          onCommit={commitLimiter}
          onSchedule={scheduleLimiterUpdate}
        />

        {/* Eco Profile Switcher */}
        <div className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-4">
          <h2 className="text-subhead font-semibold text-chrome">
            {t('perf.policyTitle')}
          </h2>
          <div className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-2 sm:grid-cols-4'}`}>
            {ecoModes.map((m) => (
              <button
                key={m.mode}
                type="button"
                aria-pressed={settings.eco.mode === m.mode}
                onClick={() => void runPerfIpc(() => api.performance.setEcoMode(m.mode))}
                className={`p-3.5 rounded-ae-lg bg-tonal-surface text-start transition-colors ${
                  settings.eco.mode === m.mode
                    ? 'ring-2 ring-[var(--aether-tonal-indigo)]'
                    : 'hover:bg-tonal-surface-high'
                }`}
              >
                <div className="flex items-center gap-2 font-semibold text-caption">
                  {m.icon}
                  {m.label}
                </div>
                <div className="text-micro text-chrome-muted mt-1">{m.desc}</div>
              </button>
            ))}
          </div>

          <div
            className={`grid gap-3 pt-3 border-t border-[var(--aether-border)] text-caption ${
              compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'
            }`}
          >
            <div className="flex items-center justify-between gap-2">
              <span>{t('perf.autoHibernate')}</span>
              <select
                aria-label={t('perf.autoHibernate')}
                value={settings.eco.hibernateAfterMinutes}
                onChange={(e) =>
                  void runPerfIpc(() =>
                    api.performance.updateEcoPolicy({
                      hibernateAfterMinutes: Number(e.target.value),
                    })
                  )
                }
                className="px-2.5 py-1.5 rounded-ae-lg bg-tonal-surface border border-transparent focus:border-accent text-caption"
              >
                <option value={0}>{t('common.disabled')}</option>
                <option value={2}>2 {t('common.min')}</option>
                <option value={5}>5 {t('common.min')}</option>
                <option value={15}>15 {t('common.min')}</option>
                <option value={30}>30 {t('common.min')}</option>
                <option value={60}>60 {t('common.min')}</option>
              </select>
            </div>
            <div className="flex items-center justify-between gap-2">
              <span>{t('perf.throttleBg')}</span>
              <ToggleSwitch
                ariaLabel={t('perf.throttleBg')}
                checked={settings.eco.throttleBackgroundTabs}
                onChange={(v) =>
                  void runPerfIpc(() =>
                    api.performance.updateEcoPolicy({ throttleBackgroundTabs: v })
                  )
                }
              />
            </div>
            <div className="flex items-center justify-between gap-2">
              <span>{t('perf.blockHeavyMedia')}</span>
              <ToggleSwitch
                ariaLabel={t('perf.blockHeavyMedia')}
                checked={settings.eco.blockHeavyMedia}
                onChange={(v) =>
                  void runPerfIpc(() => api.performance.updateEcoPolicy({ blockHeavyMedia: v }))
                }
              />
            </div>
            <div className="flex items-center justify-between gap-2">
              <span>{t('perf.aggressiveGc')}</span>
              <ToggleSwitch
                ariaLabel={t('perf.aggressiveGc')}
                checked={settings.eco.aggressiveGc}
                onChange={(v) =>
                  void runPerfIpc(() => api.performance.updateEcoPolicy({ aggressiveGc: v }))
                }
              />
            </div>
            <div className="flex items-center justify-between gap-2">
              <span>{t('settings.suspendMedia')}</span>
              <ToggleSwitch
                ariaLabel={t('settings.suspendMedia')}
                checked={settings.eco.suspendAudiolessBackgroundMedia}
                onChange={(v) =>
                  void runPerfIpc(() =>
                    api.performance.updateEcoPolicy({ suspendAudiolessBackgroundMedia: v })
                  )
                }
              />
            </div>
          </div>
        </div>

        <LiveTaskManager
          compact={compact}
          runPerfIpc={runPerfIpc}
          onKillTabProcess={handleKillTabProcess}
        />
      </div>
    </div>
  );
};
