import React, { useEffect, useRef, useState } from 'react';
import {
  Activity,
  Cpu,
  Flame,
  Gauge,
  Leaf,
  MemoryStick,
  Moon,
  Network,
  Sliders,
  Sparkles,
  Square,
  Sun,
  XCircle,
  Zap,
} from 'lucide-react';
import { DEFAULT_RESOURCE_LIMITER } from '@shared/constants';
import type { EcoMode, ResourceLimiterConfig } from '@shared/types';
import { useMetrics, useSettings, useTabsCore, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { formatKB, formatMB } from '../../utils/format';
import { ToggleSwitch } from '../ToggleSwitch';

export const PerformancePage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const { api, settings } = useSettings();
  const { metrics } = useMetrics();
  const { showToast } = useToast();
  const { tabs } = useTabsCore();
  const { t } = useI18n();

  const remoteLimiter: ResourceLimiterConfig = settings.resourceLimiter ?? DEFAULT_RESOURCE_LIMITER;
  const [limiter, setLimiter] = useState<ResourceLimiterConfig>(remoteLimiter);
  const [trimming, setTrimming] = useState(false);
  const limiterTimerRef = useRef<number | null>(null);

  useEffect(() => {
    setLimiter(settings.resourceLimiter ?? DEFAULT_RESOURCE_LIMITER);
  }, [settings.resourceLimiter]);

  useEffect(() => {
    return () => {
      if (limiterTimerRef.current !== null) {
        window.clearTimeout(limiterTimerRef.current);
      }
    };
  }, []);

  const commitLimiter = async (patch: Partial<ResourceLimiterConfig>) => {
    const next = { ...limiter, ...patch };
    setLimiter(next);
    try {
      await api.performance.updateLimiter(patch);
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    }
  };

  const scheduleLimiterUpdate = (patch: Partial<ResourceLimiterConfig>) => {
    const next = { ...limiter, ...patch };
    setLimiter(next);
    if (limiterTimerRef.current !== null) {
      window.clearTimeout(limiterTimerRef.current);
    }
    limiterTimerRef.current = window.setTimeout(() => {
      api.performance
        .updateLimiter(patch)
        .catch(() => showToast(t('common.actionFailed'), 'error'));
    }, 150);
  };

  const ecoModes: { mode: EcoMode; label: string; desc: string; icon: React.ReactNode }[] = [
    {
      mode: 'performance',
      label: t('eco.performance'),
      desc: t('eco.performanceDesc'),
      icon: <Flame className="w-4 h-4 text-[var(--aether-info-fg)]" />,
    },
    {
      mode: 'balanced',
      label: t('eco.balanced'),
      desc: t('eco.balancedDesc'),
      icon: <Gauge className="w-4 h-4 text-accent" />,
    },
    {
      mode: 'eco',
      label: t('eco.eco'),
      desc: t('eco.ecoDesc'),
      icon: <Leaf className="w-4 h-4 text-[var(--aether-success-fg)]" />,
    },
    {
      mode: 'ultra-eco',
      label: t('eco.ultraEco'),
      desc: t('eco.ultraEcoDesc'),
      icon: <Zap className="w-4 h-4 text-[var(--aether-warning-fg)]" />,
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

  const handleKillTabProcess = async (tabId: string, title: string) => {
    try {
      const ok = await api.performance.killTab(tabId);
      if (ok) {
        showToast(`${t('limiter.killTab')}: ${title}`, 'info');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const processByTabId = new Map(
    (metrics?.processes ?? []).filter((p) => p.tabId).map((p) => [p.tabId!, p])
  );

  const anyLimiterActive =
    limiter.cpuLimitEnabled || limiter.ramLimitEnabled || limiter.networkLimitEnabled;

  return (
    <div className={`h-full overflow-y-auto bg-chrome-bg text-chrome ${compact ? 'p-4' : 'p-8'}`}>
      <div className={`${compact ? '' : 'max-w-5xl mx-auto'} space-y-6`}>
        {/* Header */}
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h1 className="text-xl font-bold flex items-center gap-2">
              <Activity className="w-5 h-5 text-[var(--aether-success-fg)]" />
              {t('perf.title')}
            </h1>
            <p className="text-[12px] text-chrome-muted">{t('perf.subtitle')}</p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={trimming}
              onClick={handleTrimMemory}
              className="flex items-center gap-1.5 px-3 py-2 rounded-xl bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[12px] font-semibold disabled:opacity-50"
            >
              <Sparkles className={`w-3.5 h-3.5 text-accent ${trimming ? 'animate-spin' : ''}`} />
              {t('limiter.trimMemory')}
            </button>
            <button
              type="button"
              onClick={handleHibernateAll}
              className="flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90"
            >
              <Moon className="w-3.5 h-3.5" />
              {t('eco.hibernateNow')}
            </button>
          </div>
        </div>

        {/* Metric Cards */}
        <div className={`grid gap-3 ${compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-4'}`}>
          <MetricCard
            icon={<Cpu className="w-4 h-4 text-accent" />}
            label={t('perf.totalCpu')}
            value={metrics ? `${metrics.totalCpuPercent.toFixed(1)}%` : '0.0%'}
            sub={
              limiter.cpuLimitEnabled
                ? t('limiter.cpuCap', { percent: limiter.cpuLimitPercent })
                : metrics
                  ? `GPU: ${metrics.gpuCpuPercent.toFixed(1)}%`
                  : '—'
            }
            badge={limiter.cpuLimitEnabled ? t('limiter.activeBadge') : undefined}
          />
          <MetricCard
            icon={<MemoryStick className="w-4 h-4 text-[var(--aether-info-fg)]" />}
            label={t('perf.totalRam')}
            value={metrics ? formatMB(metrics.totalMemoryMB) : '—'}
            sub={
              limiter.ramLimitEnabled
                ? t('limiter.ramCap', { mb: limiter.ramLimitMb })
                : metrics
                  ? `GPU: ${formatMB(metrics.gpuMemoryMB)}`
                  : '—'
            }
            badge={limiter.ramLimitEnabled ? t('limiter.activeBadge') : undefined}
          />
          <MetricCard
            icon={<Moon className="w-4 h-4 text-[var(--aether-warning-fg)]" />}
            label={t('perf.ramSaved')}
            value={metrics ? formatMB(metrics.estimatedMemorySavedMB) : '0 MB'}
            sub={`${metrics?.hibernatedTabCount ?? 0} ${t('eco.sleeping')}`}
          />
          <MetricCard
            icon={<Leaf className="w-4 h-4 text-[var(--aether-success-fg)]" />}
            label={t('perf.ecoProfile')}
            value={ecoModeLabelMap[settings.eco.mode]}
            sub={`${settings.eco.backgroundFrameRate} FPS`}
          />
        </div>

        {/* GX+ Resource Limiter */}
        <div className="surface-specular rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div>
              <h2 className="text-[13px] font-semibold flex items-center gap-2">
                <Sliders className="w-4 h-4 text-accent" />
                {t('limiter.title')}
                {anyLimiterActive && (
                  <span className="px-2 py-0.5 rounded-full bg-accent-soft text-accent text-[10px] font-semibold">
                    {t('limiter.activeBadge')}
                  </span>
                )}
              </h2>
              <p className="text-[11px] text-chrome-muted">{t('limiter.subtitle')}</p>
            </div>
          </div>

          <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 md:grid-cols-3'}`}>
            {/* CPU Limiter */}
            <div
              className={`rounded-xl border p-3.5 space-y-3 ${
                limiter.cpuLimitEnabled
                  ? 'border-accent bg-accent-soft/40'
                  : 'border-chrome bg-chrome-bg'
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-[12px] font-semibold flex items-center gap-1.5">
                  <Cpu className="w-3.5 h-3.5 text-accent" />
                  {t('limiter.cpuLimit')}
                </span>
                <ToggleSwitch
                  ariaLabel={t('limiter.cpuLimit')}
                  checked={limiter.cpuLimitEnabled}
                  onChange={(v) => commitLimiter({ cpuLimitEnabled: v })}
                />
              </div>
              <div className="space-y-1.5">
                <div className="flex items-center justify-between text-[11px] text-chrome-muted">
                  <span>{t('limiter.cpuCap', { percent: limiter.cpuLimitPercent })}</span>
                  <span className="font-mono tabular-nums text-chrome">
                    {limiter.cpuLimitPercent}%
                  </span>
                </div>
                <input
                  type="range"
                  min={10}
                  max={100}
                  step={5}
                  aria-label={t('limiter.cpuLimit')}
                  disabled={!limiter.cpuLimitEnabled}
                  value={limiter.cpuLimitPercent}
                  onChange={(e) =>
                    scheduleLimiterUpdate({ cpuLimitPercent: Number(e.target.value) })
                  }
                  className="w-full accent-[var(--aether-accent)] disabled:opacity-40"
                />
                <div className="flex justify-between text-[10px] text-chrome-muted tabular-nums">
                  <span>10%</span>
                  <span>50%</span>
                  <span>100%</span>
                </div>
              </div>
            </div>

            {/* RAM Limiter */}
            <div
              className={`rounded-xl border p-3.5 space-y-3 ${
                limiter.ramLimitEnabled
                  ? 'border-accent bg-[var(--aether-info-bg)]'
                  : 'border-chrome bg-chrome-bg'
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-[12px] font-semibold flex items-center gap-1.5">
                  <MemoryStick className="w-3.5 h-3.5 text-[var(--aether-info-fg)]" />
                  {t('limiter.ramLimit')}
                </span>
                <ToggleSwitch
                  ariaLabel={t('limiter.ramLimit')}
                  checked={limiter.ramLimitEnabled}
                  onChange={(v) => commitLimiter({ ramLimitEnabled: v })}
                />
              </div>
              <div className="space-y-1.5">
                <div className="flex items-center justify-between text-[11px] text-chrome-muted">
                  <span>{t('limiter.ramCap', { mb: limiter.ramLimitMb })}</span>
                  <span className="font-mono tabular-nums text-chrome">
                    {(limiter.ramLimitMb / 1024).toFixed(1)} GB
                  </span>
                </div>
                <input
                  type="range"
                  min={256}
                  max={16384}
                  step={256}
                  aria-label={t('limiter.ramLimit')}
                  disabled={!limiter.ramLimitEnabled}
                  value={limiter.ramLimitMb}
                  onChange={(e) => scheduleLimiterUpdate({ ramLimitMb: Number(e.target.value) })}
                  className="w-full accent-[var(--aether-accent)] disabled:opacity-40"
                />
                <label className="flex items-center justify-between gap-2 pt-1 text-[11px] text-chrome-muted">
                  <span className="leading-snug">{t('limiter.ramHardLimit')}</span>
                  <ToggleSwitch
                    ariaLabel={t('limiter.ramHardLimit')}
                    checked={limiter.ramHardLimit}
                    disabled={!limiter.ramLimitEnabled}
                    onChange={(v) => commitLimiter({ ramHardLimit: v })}
                  />
                </label>
              </div>
            </div>

            {/* Network Limiter */}
            <div
              className={`rounded-xl border p-3.5 space-y-3 ${
                limiter.networkLimitEnabled
                  ? 'border-accent bg-[var(--aether-success-bg)]'
                  : 'border-chrome bg-chrome-bg'
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-[12px] font-semibold flex items-center gap-1.5">
                  <Network className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />
                  {t('limiter.networkLimit')}
                </span>
                <ToggleSwitch
                  ariaLabel={t('limiter.networkLimit')}
                  checked={limiter.networkLimitEnabled}
                  onChange={(v) => commitLimiter({ networkLimitEnabled: v })}
                />
              </div>
              <div className="grid grid-cols-2 gap-2 text-[11px]">
                <label className="space-y-1">
                  <span className="text-chrome-muted block truncate">
                    {t('limiter.downloadCap')}
                  </span>
                  <input
                    type="number"
                    min={0}
                    step={64}
                    disabled={!limiter.networkLimitEnabled}
                    value={limiter.networkDownloadKbps}
                    placeholder={t('limiter.unlimited')}
                    onChange={(e) =>
                      scheduleLimiterUpdate({
                        networkDownloadKbps: Math.max(0, Number(e.target.value) || 0),
                      })
                    }
                    className="w-full px-2 py-1 rounded-lg bg-chrome-surface border border-chrome text-[12px] font-mono outline-none focus:border-accent disabled:opacity-40"
                  />
                </label>
                <label className="space-y-1">
                  <span className="text-chrome-muted block truncate">{t('limiter.uploadCap')}</span>
                  <input
                    type="number"
                    min={0}
                    step={64}
                    disabled={!limiter.networkLimitEnabled}
                    value={limiter.networkUploadKbps}
                    placeholder={t('limiter.unlimited')}
                    onChange={(e) =>
                      scheduleLimiterUpdate({
                        networkUploadKbps: Math.max(0, Number(e.target.value) || 0),
                      })
                    }
                    className="w-full px-2 py-1 rounded-lg bg-chrome-surface border border-chrome text-[12px] font-mono outline-none focus:border-accent disabled:opacity-40"
                  />
                </label>
              </div>
              <div className="flex flex-wrap gap-1">
                {[
                  { label: '512 KB/s', down: 512, up: 256 },
                  { label: '2 MB/s', down: 2048, up: 1024 },
                  { label: '10 MB/s', down: 10240, up: 5120 },
                  { label: t('limiter.unlimited'), down: 0, up: 0 },
                ].map((preset) => (
                  <button
                    key={preset.label}
                    type="button"
                    disabled={!limiter.networkLimitEnabled}
                    onClick={() =>
                      commitLimiter({
                        networkDownloadKbps: preset.down,
                        networkUploadKbps: preset.up,
                      })
                    }
                    className="px-2 py-0.5 rounded bg-chrome-surface border border-chrome hover:border-accent text-[10px] text-chrome-muted hover:text-chrome disabled:opacity-40"
                  >
                    {preset.label}
                  </button>
                ))}
              </div>
            </div>
          </div>
        </div>

        {/* Eco Profile Switcher */}
        <div className="surface-specular rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-4">
          <h2 className="text-[13px] font-semibold">{t('perf.policyTitle')}</h2>
          <div className={`grid gap-2 ${compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-4'}`}>
            {ecoModes.map((m) => (
              <button
                key={m.mode}
                type="button"
                onClick={() => api.performance.setEcoMode(m.mode)}
                className={`p-3 rounded-xl border text-left transition-colors ${
                  settings.eco.mode === m.mode
                    ? 'border-accent bg-accent-soft'
                    : 'border-chrome bg-chrome-bg hover:bg-chrome-hover'
                }`}
              >
                <div className="flex items-center gap-2 font-semibold text-[12px]">
                  {m.icon}
                  {m.label}
                </div>
                <div className="text-[11px] text-chrome-muted mt-1">{m.desc}</div>
              </button>
            ))}
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-2 border-t border-chrome text-[12px]">
            <div className="flex items-center justify-between gap-2">
              <span>{t('perf.autoHibernate')}</span>
              <select
                value={settings.eco.hibernateAfterMinutes}
                onChange={(e) =>
                  api.performance.updateEcoPolicy({
                    hibernateAfterMinutes: Number(e.target.value),
                  })
                }
                className="px-2 py-1 rounded-lg bg-chrome-bg border border-chrome text-[12px]"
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
                onChange={(v) => api.performance.updateEcoPolicy({ throttleBackgroundTabs: v })}
              />
            </div>
            <div className="flex items-center justify-between gap-2">
              <span>{t('perf.blockHeavyMedia')}</span>
              <ToggleSwitch
                ariaLabel={t('perf.blockHeavyMedia')}
                checked={settings.eco.blockHeavyMedia}
                onChange={(v) => api.performance.updateEcoPolicy({ blockHeavyMedia: v })}
              />
            </div>
            <div className="flex items-center justify-between gap-2">
              <span>{t('perf.aggressiveGc')}</span>
              <ToggleSwitch
                ariaLabel={t('perf.aggressiveGc')}
                checked={settings.eco.aggressiveGc}
                onChange={(v) => api.performance.updateEcoPolicy({ aggressiveGc: v })}
              />
            </div>
            <div className="flex items-center justify-between gap-2">
              <span>{t('settings.suspendMedia')}</span>
              <ToggleSwitch
                ariaLabel={t('settings.suspendMedia')}
                checked={settings.eco.suspendAudiolessBackgroundMedia}
                onChange={(v) =>
                  api.performance.updateEcoPolicy({ suspendAudiolessBackgroundMedia: v })
                }
              />
            </div>
          </div>
        </div>

        {/* Live Task Manager Table */}
        <div className="surface-specular rounded-2xl bg-chrome-surface border border-chrome overflow-hidden">
          <div className="px-4 py-3 border-b border-chrome flex items-center justify-between gap-2">
            <h2 className="text-[13px] font-semibold">{t('perf.tasksTitle')}</h2>
            <span className="text-[11px] text-chrome-muted tabular-nums">
              {metrics?.processes.length ?? 0} {t('perf.processesUnit')} •{' '}
              {t('workspace.tabsCount', { count: tabs.length })}
            </span>
          </div>
          <div className="overflow-x-auto">
            <table className="w-full text-left text-[12px]">
              <thead className="bg-chrome-elevated text-chrome-muted text-[11px] uppercase">
                <tr>
                  <th className="px-4 py-2">{t('perf.colTask')}</th>
                  <th className="px-3 py-2">{t('perf.colType')}</th>
                  <th className="px-3 py-2 text-right">{t('perf.colCpu')}</th>
                  <th className="px-3 py-2 text-right">{t('perf.colMemory')}</th>
                  <th className="px-4 py-2 text-right">{t('perf.colActions')}</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[var(--aether-border)]">
                {/* Core / GPU / Main processes */}
                {(metrics?.processes ?? [])
                  .filter((p) => !p.tabId)
                  .map((proc) => (
                    <tr key={`proc-${proc.pid}`} className="hover:bg-chrome-hover/50">
                      <td className="px-4 py-2.5 font-medium truncate max-w-[260px]">
                        {proc.name}{' '}
                        <span className="text-[10px] text-chrome-muted font-mono">
                          PID {proc.pid}
                        </span>
                      </td>
                      <td className="px-3 py-2.5">
                        <span className="px-2 py-0.5 rounded bg-chrome-elevated text-[10px]">
                          {proc.type}
                        </span>
                      </td>
                      <td className="px-3 py-2.5 text-right tabular-nums">
                        {proc.cpuPercent.toFixed(1)}%
                      </td>
                      <td className="px-3 py-2.5 text-right tabular-nums">
                        {formatKB(proc.memoryKB)}
                      </td>
                      <td className="px-4 py-2.5 text-right text-chrome-muted text-[11px]">
                        {t('perf.core')}
                      </td>
                    </tr>
                  ))}

                {/* All Tabs */}
                {tabs.map((tab) => {
                  const proc = processByTabId.get(tab.id);
                  const cpuVal = tab.isHibernated
                    ? 0
                    : proc?.cpuPercent ?? tab.cpuPercent ?? 0;
                  const memKB = tab.isHibernated ? 0 : proc?.memoryKB ?? tab.memoryKB ?? 0;
                  const tabLabel = tab.title || tab.url;

                  return (
                    <tr key={tab.id} className="hover:bg-chrome-hover/50">
                      <td
                        className="px-4 py-2.5 max-w-[260px] cursor-pointer"
                        onClick={() => api.tabs.activate(tab.id)}
                      >
                        <div className="font-medium truncate flex items-center gap-1.5">
                          {tab.isHibernated && (
                            <Moon className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0" />
                          )}
                          <span className="truncate">{tabLabel}</span>
                        </div>
                        {proc && (
                          <div className="text-[10px] text-chrome-muted font-mono">
                            PID {proc.pid}
                          </div>
                        )}
                      </td>
                      <td className="px-3 py-2.5">
                        {tab.isHibernated ? (
                          <span className="px-2 py-0.5 rounded bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-[10px] font-medium">
                            {t('tabs.hibernated')}
                          </span>
                        ) : tab.isSuspended ? (
                          <span className="px-2 py-0.5 rounded bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)] text-[10px] font-medium">
                            {t('eco.sleeping')}
                          </span>
                        ) : (
                          <span className="px-2 py-0.5 rounded bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] text-[10px] font-medium">
                            {t('perf.activeTab')}
                          </span>
                        )}
                      </td>
                      <td className="px-3 py-2.5 text-right tabular-nums">
                        {cpuVal.toFixed(1)}%
                      </td>
                      <td className="px-3 py-2.5 text-right tabular-nums">
                        {tab.isHibernated ? '< 1 MB' : formatKB(memKB)}
                      </td>
                      <td className="px-4 py-2.5 text-right">
                        <div className="inline-flex items-center gap-1">
                          <button
                            type="button"
                            aria-label={`${tab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')}: ${tabLabel}`}
                            title={tab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
                            onClick={() =>
                              tab.isHibernated
                                ? api.tabs.wake(tab.id)
                                : api.tabs.hibernate(tab.id)
                            }
                            className="p-1 rounded hover:bg-chrome-elevated text-[var(--aether-warning-fg)]"
                          >
                            {tab.isHibernated ? (
                              <Sun className="w-3.5 h-3.5" />
                            ) : (
                              <Moon className="w-3.5 h-3.5" />
                            )}
                          </button>
                          {!tab.isHibernated && (
                            <button
                              type="button"
                              aria-label={`${t('limiter.killTab')}: ${tabLabel}`}
                              title={t('limiter.killTab')}
                              onClick={() => handleKillTabProcess(tab.id, tabLabel)}
                              className="p-1 rounded hover:bg-[var(--aether-warning-bg)] text-chrome-muted hover:text-[var(--aether-warning-fg)]"
                            >
                              <Square className="w-3.5 h-3.5" />
                            </button>
                          )}
                          {!tab.isPinned && (
                            <button
                              type="button"
                              aria-label={`${t('tabs.closeTab')}: ${tabLabel}`}
                              title={t('tabs.closeTab')}
                              onClick={() => api.tabs.close(tab.id)}
                              className="p-1 rounded hover:bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]"
                            >
                              <XCircle className="w-3.5 h-3.5" />
                            </button>
                          )}
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </div>
      </div>
    </div>
  );
};

const MetricCard: React.FC<{
  icon: React.ReactNode;
  label: string;
  value: string;
  sub: string;
  badge?: string;
}> = ({ icon, label, value, sub, badge }) => (
  <div className="surface-specular p-4 rounded-2xl bg-chrome-surface border border-chrome space-y-1">
    <div className="flex items-center justify-between text-[11px] text-chrome-muted">
      <span className="truncate">{label}</span>
      {icon}
    </div>
    <div className="flex items-baseline gap-2">
      <div className="text-xl font-bold tabular-nums truncate">{value}</div>
      {badge && (
        <span className="px-1.5 py-0.5 rounded bg-accent-soft text-accent text-[9px] font-semibold shrink-0">
          {badge}
        </span>
      )}
    </div>
    <div className="text-[11px] text-chrome-muted truncate">{sub}</div>
  </div>
);
