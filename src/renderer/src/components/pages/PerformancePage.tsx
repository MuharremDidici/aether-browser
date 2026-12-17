import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Activity,
  ArrowDown,
  ArrowUp,
  Cpu,
  Flame,
  Gauge,
  Leaf,
  MemoryStick,
  Moon,
  Network,
  RefreshCw,
  Search,
  Sliders,
  Square,
  Sun,
  X,
  XCircle,
  Zap,
} from 'lucide-react';
import { DEFAULT_RESOURCE_LIMITER } from '@shared/constants';
import type { EcoMode, ResourceLimiterConfig, SystemMetrics } from '@shared/types';

type ExtendedSystemMetrics = SystemMetrics & {
  gpuProcessCpuPercent?: number;
  estimatedRamSavedMb?: number;
  ramSavedMb?: number;
};
import {
  useApi,
  useMetrics,
  useSettingsCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { formatKB, formatMB } from '../../utils/format';
import { useVirtualList } from '../../hooks/useVirtualList';
import { ToggleSwitch } from '../ToggleSwitch';

type SortColumn = 'name' | 'cpu' | 'memory';
type SortDirection = 'asc' | 'desc';
type TaskFilter = 'all' | 'active' | 'hibernated' | 'core';

interface TelemetrySample {
  cpu: number;
  ramMb: number;
}

const MAX_SPARKLINE_SAMPLES = 30;

function buildSparklinePoints(values: number[], maxVal: number, width: number, height: number): string {
  if (values.length === 0) return '';
  const safeMax = Math.max(1, maxVal);
  if (values.length === 1) {
    const y = height - (Math.min(safeMax, Math.max(0, values[0] ?? 0)) / safeMax) * (height - 4) - 2;
    return `0,${y.toFixed(1)} ${width},${y.toFixed(1)}`;
  }
  return values
    .map((val, idx) => {
      const x = (idx / (values.length - 1)) * width;
      const clamped = Math.min(safeMax, Math.max(0, val));
      const y = height - (clamped / safeMax) * (height - 4) - 2;
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(' ');
}

function buildSparklineArea(points: string, width: number, height: number): string {
  if (!points) return '';
  return `0,${height} ${points} ${width},${height}`;
}

const LiveMetricsSummary: React.FC<{
  compact: boolean;
  limiter: ResourceLimiterConfig;
  ecoModeLabel: string;
  backgroundFrameRate: number;
}> = React.memo(({ compact, limiter, ecoModeLabel, backgroundFrameRate }) => {
  const { metrics } = useMetrics();
  const { t } = useI18n();
  const [samples, setSamples] = useState<TelemetrySample[]>([]);

  useEffect(() => {
    if (!metrics) return;
    setSamples((prev) => [
      ...prev.slice(-(MAX_SPARKLINE_SAMPLES - 1)),
      { cpu: metrics.totalCpuPercent, ramMb: metrics.totalMemoryMB },
    ]);
  }, [metrics]);

  const cpuSparkPoints = useMemo(
    () => buildSparklinePoints(samples.map((s) => s.cpu), 100, 180, 36),
    [samples]
  );
  const maxRamSample = useMemo(
    () => Math.max(512, ...samples.map((s) => s.ramMb)),
    [samples]
  );
  const ramSparkPoints = useMemo(
    () => buildSparklinePoints(samples.map((s) => s.ramMb), maxRamSample, 180, 36),
    [samples, maxRamSample]
  );

  const extMetrics = metrics as ExtendedSystemMetrics | null;
  const gpuProcessCpu = extMetrics
    ? (extMetrics.gpuProcessCpuPercent ?? extMetrics.gpuCpuPercent)
    : null;
  const gpuVramMB =
    metrics && typeof metrics.gpuVramMB === 'number' && metrics.gpuVramMB > 0
      ? metrics.gpuVramMB
      : null;
  const gpuVramDisplay = metrics
    ? formatMB(gpuVramMB ?? metrics.gpuMemoryMB)
    : '—';
  const gpuUsageDisplay =
    metrics && typeof metrics.gpuUsagePct === 'number'
      ? `${metrics.gpuUsagePct.toFixed(1)}%`
      : '—';
  const gpuAdapterDisplay =
    metrics?.gpuAdapterName?.trim() || t('perf.gpuUnknownAdapter');
  const estimatedRamSaved = extMetrics
    ? (extMetrics.estimatedRamSavedMb ?? extMetrics.ramSavedMb ?? extMetrics.estimatedMemorySavedMB)
    : 0;

  return (
    <>
      {/* Metric Cards */}
      <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-2 sm:grid-cols-4'}`}>
        <MetricCard
          icon={<Cpu className="w-4 h-4 text-accent" />}
          label={t('perf.totalCpu')}
          value={metrics ? `${metrics.totalCpuPercent.toFixed(1)}%` : '—'}
          sub={
            limiter.cpuLimitEnabled
              ? t('limiter.cpuCap', { percent: limiter.cpuLimitPercent })
              : gpuProcessCpu !== null
                ? `${t('perf.gpuProcessCpu')}: ${gpuProcessCpu.toFixed(1)}%`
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
          label={t('perf.estRamSaved')}
          value={formatMB(estimatedRamSaved)}
          sub={`${metrics?.hibernatedTabCount ?? 0} ${t('eco.sleeping')}`}
        />
        <MetricCard
          icon={<Leaf className="w-4 h-4 text-[var(--aether-success-fg)]" />}
          label={t('perf.ecoProfile')}
          value={ecoModeLabel}
          sub={`${backgroundFrameRate} FPS`}
        />
      </div>

      {/* Windows DXGI VRAM, PDH GPU Engine & Chromium GPU Process Telemetry */}
      <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 space-y-3.5">
        <div className="flex flex-wrap items-center justify-between gap-2 text-[12px]">
          <span className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)] flex items-center gap-1.5">
            <Gauge className="w-3.5 h-3.5 shrink-0" />
            {t('perf.gpuAdapter')}
          </span>
          <span className="px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11px] font-mono text-chrome-secondary truncate max-w-full">
            {gpuAdapterDisplay}
          </span>
        </div>
        <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-3'}`}>
          <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] px-3.5 py-3 space-y-0.5">
            <div className="text-[11px] text-chrome-muted">{t('perf.gpuVram')}</div>
            <div className="font-display text-[17px] font-bold tabular-nums text-[var(--aether-tonal-indigo)]">{gpuVramDisplay}</div>
            {metrics && gpuVramMB !== null && metrics.gpuMemoryMB > 0 && (
              <div className="text-[10.5px] font-mono text-chrome-muted tabular-nums">
                GPU: {formatMB(metrics.gpuMemoryMB)}
              </div>
            )}
          </div>
          <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] px-3.5 py-3 space-y-0.5">
            <div className="text-[11px] text-chrome-muted">{t('perf.gpuUsage')}</div>
            <div className="font-display text-[17px] font-bold tabular-nums text-[var(--aether-tonal-teal)]">{gpuUsageDisplay}</div>
          </div>
          <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] px-3.5 py-3 space-y-0.5">
            <div className="text-[11px] text-chrome-muted">{t('perf.gpuProcessCpu')}</div>
            <div className="font-display text-[17px] font-bold tabular-nums text-chrome">
              {gpuProcessCpu !== null ? `${gpuProcessCpu.toFixed(1)}%` : '—'}
            </div>
          </div>
        </div>
      </div>

      {/* Zero-Overhead Live SVG CPU / RAM Sparkline History (fixed-height placeholder when warming up) */}
      <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 space-y-3">
        <div className="flex items-center justify-between gap-2 text-[12px]">
          <span className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)] flex items-center gap-1.5">
            <Activity className="w-3.5 h-3.5 shrink-0" />
            {t('perf.liveTelemetry')}
          </span>
          <div className="flex items-center gap-3 text-[11px] tabular-nums">
            <span className="inline-flex items-center gap-1 text-[var(--aether-tonal-indigo)]">
              <span className="w-2 h-2 rounded-full bg-[var(--aether-tonal-indigo)]" />
              {t('perf.colCpu')}
            </span>
            <span className="inline-flex items-center gap-1 text-[var(--aether-tonal-teal)]">
              <span className="w-2 h-2 rounded-full bg-[var(--aether-tonal-teal)]" />
              {t('perf.colMemory')}
            </span>
          </div>
        </div>
        <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-2'}`}>
          <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3.5 space-y-1.5">
            <div className="flex items-center justify-between text-[11px] tabular-nums">
              <span className="text-chrome-muted font-medium">{t('perf.totalCpu')}</span>
              <span className="font-mono font-semibold text-[var(--aether-tonal-indigo)]">
                {metrics ? `${metrics.totalCpuPercent.toFixed(1)}%` : '—'}
              </span>
            </div>
            {samples.length > 0 ? (
              <svg
                viewBox="0 0 180 36"
                className="w-full h-9 overflow-visible"
                aria-label={t('perf.totalCpu')}
              >
                <polygon
                  fill="var(--aether-tonal-indigo)"
                  fillOpacity="0.14"
                  points={buildSparklineArea(cpuSparkPoints, 180, 36)}
                />
                <polyline
                  fill="none"
                  stroke="var(--aether-tonal-indigo)"
                  strokeWidth="2"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                  points={cpuSparkPoints}
                />
              </svg>
            ) : (
              <div className="h-9 flex items-center text-[11px] text-chrome-muted/70" aria-hidden="true">
                —
              </div>
            )}
          </div>
          <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3.5 space-y-1.5">
            <div className="flex items-center justify-between text-[11px] tabular-nums">
              <span className="text-chrome-muted font-medium">{t('perf.totalRam')}</span>
              <span className="font-mono font-semibold text-[var(--aether-tonal-teal)]">
                {metrics ? formatMB(metrics.totalMemoryMB) : '—'}
              </span>
            </div>
            {samples.length > 0 ? (
              <svg
                viewBox="0 0 180 36"
                className="w-full h-9 overflow-visible"
                aria-label={t('perf.totalRam')}
              >
                <polygon
                  fill="var(--aether-tonal-teal)"
                  fillOpacity="0.14"
                  points={buildSparklineArea(ramSparkPoints, 180, 36)}
                />
                <polyline
                  fill="none"
                  stroke="var(--aether-tonal-teal)"
                  strokeWidth="2"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                  points={ramSparkPoints}
                />
              </svg>
            ) : (
              <div className="h-9 flex items-center text-[11px] text-chrome-muted/70" aria-hidden="true">
                —
              </div>
            )}
          </div>
        </div>
      </div>
    </>
  );
});
LiveMetricsSummary.displayName = 'LiveMetricsSummary';

const CoreProcessRow: React.FC<{
  proc: { pid: number; name: string; type: string; cpuPercent: number; memoryKB: number };
  compact: boolean;
}> = React.memo(({ proc, compact }) => {
  const { t } = useI18n();
  return (
    <tr className="hover:bg-chrome-hover/50">
      <td className="px-4 py-2.5 font-medium truncate max-w-[200px] sm:max-w-[260px]">
        {proc.name}{' '}
        <span className="text-[11px] text-chrome-muted font-mono">
          {t('perf.pidLabel', { pid: proc.pid })}
        </span>
      </td>
      {!compact && (
        <td className="px-3 py-2.5">
          <span className="px-2 py-0.5 rounded bg-chrome-elevated text-[11px]">{proc.type}</span>
        </td>
      )}
      <td className="px-3 py-2.5 text-right tabular-nums">{proc.cpuPercent.toFixed(1)}%</td>
      <td className="px-3 py-2.5 text-right tabular-nums">{formatKB(proc.memoryKB)}</td>
      <td className="px-4 py-2.5 text-right text-chrome-muted text-[11px]">{t('perf.core')}</td>
    </tr>
  );
});
CoreProcessRow.displayName = 'CoreProcessRow';

const TabTaskRow: React.FC<{
  tabId: string;
  isHibernated: boolean;
  isSuspended: boolean;
  isPinned: boolean;
  pid?: number;
  cpuVal: number;
  memKB: number;
  maxTaskMemKB: number;
  tabLabel: string;
  compact: boolean;
  confirmingKill: boolean;
  onActivate: (tabId: string) => void;
  onToggleHibernate: (tabId: string, isHibernated: boolean) => void;
  onRequestKill: (tabId: string) => void;
  onCancelKill: () => void;
  onConfirmKill: (tabId: string, title: string) => void;
  onCloseTab: (tabId: string) => void;
}> = React.memo(
  ({
    tabId,
    isHibernated,
    isSuspended,
    isPinned,
    pid,
    cpuVal,
    memKB,
    maxTaskMemKB,
    tabLabel,
    compact,
    confirmingKill,
    onActivate,
    onToggleHibernate,
    onRequestKill,
    onCancelKill,
    onConfirmKill,
    onCloseTab,
  }) => {
    const { t } = useI18n();
    return (
      <tr className="hover:bg-chrome-hover/50">
        <td className="px-4 py-2.5 max-w-[200px] sm:max-w-[260px]">
          <button
            type="button"
            onClick={() => onActivate(tabId)}
            className="w-full text-left cursor-pointer hover:text-accent focus-visible:outline-none focus-visible:underline"
          >
            <div className="font-medium truncate flex items-center gap-1.5">
              {isHibernated && (
                <Moon className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0" />
              )}
              <span className="truncate">{tabLabel}</span>
            </div>
            {pid !== undefined && (
              <div className="text-[11px] text-chrome-muted font-mono">
                {t('perf.pidLabel', { pid })}
              </div>
            )}
          </button>
        </td>
        {!compact && (
          <td className="px-3 py-2.5">
            {isHibernated ? (
              <span className="px-2 py-0.5 rounded bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-[11px] font-medium">
                {t('tabs.hibernated')}
              </span>
            ) : isSuspended ? (
              <span className="px-2 py-0.5 rounded bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)] text-[11px] font-medium">
                {t('eco.sleeping')}
              </span>
            ) : (
              <span className="px-2 py-0.5 rounded bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] text-[11px] font-medium">
                {t('perf.activeTab')}
              </span>
            )}
          </td>
        )}
        <td className="px-3 py-2.5 text-right tabular-nums">{cpuVal.toFixed(1)}%</td>
        <td className="px-3 py-2.5 text-right tabular-nums">
          <div className="inline-flex flex-col items-end gap-1">
            <span>{isHibernated ? t('common.lessThanOneMb') : formatKB(memKB)}</span>
            {!isHibernated && memKB > 0 && (
              <div className="w-16 h-1 rounded-full bg-chrome-bg overflow-hidden">
                <div
                  className="h-full bg-accent rounded-full"
                  style={{
                    width: `${Math.min(100, Math.max(6, Math.round((memKB / maxTaskMemKB) * 100)))}%`,
                  }}
                />
              </div>
            )}
          </div>
        </td>
        <td className="px-4 py-2.5 text-right">
          <div className="inline-flex items-center gap-1">
            <button
              type="button"
              aria-label={`${isHibernated ? t('tabs.wake') : t('tabs.hibernate')}: ${tabLabel}`}
              title={isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
              onClick={() => onToggleHibernate(tabId, isHibernated)}
              className="p-1 rounded hover:bg-chrome-elevated text-[var(--aether-warning-fg)]"
            >
              {isHibernated ? <Sun className="w-3.5 h-3.5" /> : <Moon className="w-3.5 h-3.5" />}
            </button>
            {!isHibernated &&
              (confirmingKill ? (
                <div className="inline-flex items-center gap-1">
                  <button
                    type="button"
                    aria-label={`${t('common.confirm')} ${t('limiter.killTab')}: ${tabLabel}`}
                    onClick={() => onConfirmKill(tabId, tabLabel)}
                    className="px-1.5 py-0.5 rounded bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[10.5px] font-semibold"
                  >
                    {t('common.confirm')}
                  </button>
                  <button
                    type="button"
                    aria-label={t('common.cancel')}
                    onClick={onCancelKill}
                    className="px-1.5 py-0.5 rounded bg-chrome-surface border border-chrome text-[10.5px]"
                  >
                    {t('common.cancel')}
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  aria-label={`${t('limiter.killTab')}: ${tabLabel}`}
                  title={t('limiter.killTab')}
                  onClick={() => onRequestKill(tabId)}
                  className="p-1 rounded hover:bg-[var(--aether-warning-bg)] text-chrome-muted hover:text-[var(--aether-warning-fg)]"
                >
                  <Square className="w-3.5 h-3.5" />
                </button>
              ))}
            {!isPinned && (
              <button
                type="button"
                aria-label={`${t('tabs.closeTab')}: ${tabLabel}`}
                title={t('tabs.closeTab')}
                onClick={() => onCloseTab(tabId)}
                className="p-1 rounded hover:bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]"
              >
                <XCircle className="w-3.5 h-3.5" />
              </button>
            )}
          </div>
        </td>
      </tr>
    );
  }
);
TabTaskRow.displayName = 'TabTaskRow';

const LiveTaskManager: React.FC<{
  compact: boolean;
  runPerfIpc: (action: () => Promise<unknown>) => Promise<void>;
  onKillTabProcess: (tabId: string, title: string) => Promise<void>;
}> = React.memo(({ compact, runPerfIpc, onKillTabProcess }) => {
  const api = useApi();
  const { metrics } = useMetrics();
  const { tabs } = useTabsCore();
  const { t } = useI18n();

  const [taskSearch, setTaskSearch] = useState('');
  const [taskFilter, setTaskFilter] = useState<TaskFilter>('all');
  const [sortCol, setSortCol] = useState<SortColumn>('memory');
  const [sortDir, setSortDir] = useState<SortDirection>('desc');
  const [confirmKillTabId, setConfirmKillTabId] = useState<string | null>(null);

  const handleActivateTab = useCallback(
    (tabId: string) => {
      void runPerfIpc(() => api.tabs.activate(tabId));
    },
    [api, runPerfIpc]
  );
  const handleToggleHibernate = useCallback(
    (tabId: string, isHibernated: boolean) => {
      void runPerfIpc(() => (isHibernated ? api.tabs.wake(tabId) : api.tabs.hibernate(tabId)));
    },
    [api, runPerfIpc]
  );
  const handleRequestKill = useCallback((tabId: string) => setConfirmKillTabId(tabId), []);
  const handleCancelKill = useCallback(() => setConfirmKillTabId(null), []);
  const handleConfirmKill = useCallback(
    (tabId: string, title: string) => {
      setConfirmKillTabId(null);
      void onKillTabProcess(tabId, title);
    },
    [onKillTabProcess]
  );
  const handleCloseTab = useCallback(
    (tabId: string) => {
      setConfirmKillTabId((prev) => (prev === tabId ? null : prev));
      void runPerfIpc(() => api.tabs.close(tabId));
    },
    [api, runPerfIpc]
  );

  const processByTabId = useMemo(
    () => new Map((metrics?.processes ?? []).filter((p) => p.tabId).map((p) => [p.tabId!, p])),
    [metrics?.processes]
  );

  const toggleSort = (col: SortColumn) => {
    if (sortCol === col) {
      setSortDir((prev) => (prev === 'desc' ? 'asc' : 'desc'));
    } else {
      setSortCol(col);
      setSortDir(col === 'name' ? 'asc' : 'desc');
    }
  };

  const sortedCoreProcesses = useMemo(() => {
    if (taskFilter === 'active' || taskFilter === 'hibernated') return [];
    const q = taskSearch.trim().toLowerCase();
    const list = (metrics?.processes ?? []).filter((p) => {
      if (p.tabId) return false;
      if (!q) return true;
      return (
        p.name.toLowerCase().includes(q) ||
        p.type.toLowerCase().includes(q) ||
        String(p.pid).includes(q)
      );
    });
    return [...list].sort((a, b) => {
      const mult = sortDir === 'asc' ? 1 : -1;
      if (sortCol === 'name') return a.name.localeCompare(b.name) * mult;
      if (sortCol === 'cpu') return (a.cpuPercent - b.cpuPercent) * mult;
      return (a.memoryKB - b.memoryKB) * mult;
    });
  }, [metrics?.processes, taskSearch, taskFilter, sortCol, sortDir]);

  const sortedTabs = useMemo(() => {
    if (taskFilter === 'core') return [];
    const q = taskSearch.trim().toLowerCase();
    const mapped = tabs
      .map((tab) => {
        const proc = processByTabId.get(tab.id);
        const cpuVal = tab.isHibernated ? 0 : proc?.cpuPercent ?? tab.cpuPercent ?? 0;
        const memKB = tab.isHibernated ? 0 : proc?.memoryKB ?? tab.memoryKB ?? 0;
        const tabLabel = tab.title || tab.url;
        return { tab, proc, cpuVal, memKB, tabLabel };
      })
      .filter((item) => {
        if (taskFilter === 'active' && item.tab.isHibernated) return false;
        if (taskFilter === 'hibernated' && !item.tab.isHibernated) return false;
        if (!q) return true;
        return (
          item.tabLabel.toLowerCase().includes(q) ||
          item.tab.url.toLowerCase().includes(q) ||
          (item.proc ? String(item.proc.pid).includes(q) : false)
        );
      });

    return mapped.sort((a, b) => {
      const mult = sortDir === 'asc' ? 1 : -1;
      if (sortCol === 'name') return a.tabLabel.localeCompare(b.tabLabel) * mult;
      if (sortCol === 'cpu') return (a.cpuVal - b.cpuVal) * mult;
      return (a.memKB - b.memKB) * mult;
    });
  }, [tabs, processByTabId, taskSearch, taskFilter, sortCol, sortDir]);

  const maxTaskMemKB = useMemo(() => {
    let maxVal = 64 * 1024;
    for (const p of sortedCoreProcesses) {
      if (p.memoryKB > maxVal) maxVal = p.memoryKB;
    }
    for (const item of sortedTabs) {
      if (item.memKB > maxVal) maxVal = item.memKB;
    }
    return maxVal;
  }, [sortedCoreProcesses, sortedTabs]);

  const renderSortIcon = (col: SortColumn) => {
    if (sortCol !== col) return null;
    return sortDir === 'asc' ? (
      <ArrowUp className="w-3 h-3 inline ml-1" />
    ) : (
      <ArrowDown className="w-3 h-3 inline ml-1" />
    );
  };

  const getAriaSort = (col: SortColumn): 'ascending' | 'descending' | 'none' => {
    if (sortCol !== col) return 'none';
    return sortDir === 'asc' ? 'ascending' : 'descending';
  };

  const taskRows = useMemo(
    () => [
      ...sortedCoreProcesses.map((proc) => ({
        kind: 'core' as const,
        key: `proc-${proc.pid}`,
        proc,
      })),
      ...sortedTabs.map((item) => ({
        kind: 'tab' as const,
        key: item.tab.id,
        item,
      })),
    ],
    [sortedCoreProcesses, sortedTabs]
  );

  const TASK_ROW_HEIGHT = 44;
  const taskVirtual = useVirtualList({
    items: taskRows,
    itemHeight: TASK_ROW_HEIGHT,
    overscan: 6,
  });
  const topSpacerHeight = taskVirtual.offsetY;
  const bottomSpacerHeight = Math.max(
    0,
    taskVirtual.totalHeight - taskVirtual.offsetY - taskVirtual.visibleItems.length * TASK_ROW_HEIGHT
  );

  return (
    <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] overflow-hidden">
      <div className="px-5 py-4 border-b border-[var(--aether-border)] space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
            {t('perf.tasksTitle')}
          </h2>
          <div className="flex flex-wrap items-center gap-2">
            <div className="flex items-center gap-1.5 h-8 px-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus-within:border-accent shadow-[var(--aether-shadow-rest)]">
              <Search className="w-3 h-3 text-chrome-muted shrink-0" />
              <input
                value={taskSearch}
                onChange={(e) => setTaskSearch(e.target.value)}
                placeholder={t('perf.filterTasks')}
                aria-label={t('perf.filterTasks')}
                className="w-36 sm:w-44 bg-transparent text-[11.5px] outline-none placeholder:text-chrome-muted"
              />
              {taskSearch && (
                <button
                  type="button"
                  aria-label={t('common.clear')}
                  onClick={() => setTaskSearch('')}
                  className="text-chrome-muted hover:text-chrome"
                >
                  <X className="w-3 h-3" />
                </button>
              )}
            </div>
            <span className="font-mono text-[11px] text-chrome-muted tabular-nums">
              {metrics?.processes.length ?? 0} {t('perf.processesUnit')} •{' '}
              {t('workspace.tabsCount', { count: tabs.length })}
            </span>
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-1.5">
          {(
            [
              { id: 'all', label: t('common.all') },
              { id: 'active', label: t('perf.activeTab') },
              { id: 'hibernated', label: t('tabs.hibernated') },
              { id: 'core', label: t('perf.core') },
            ] as Array<{ id: TaskFilter; label: string }>
          ).map((pill) => (
            <button
              key={pill.id}
              type="button"
              aria-pressed={taskFilter === pill.id}
              onClick={() => setTaskFilter(pill.id)}
              className={`h-7 px-3 rounded-full text-[11px] font-medium transition-colors ${
                taskFilter === pill.id
                  ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-semibold'
                  : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-chrome-muted hover:text-chrome'
              }`}
            >
              {pill.label}
            </button>
          ))}
        </div>
      </div>
      <div
        ref={taskVirtual.containerRef}
        onScroll={taskVirtual.onScroll}
        className="overflow-x-auto overflow-y-auto max-h-[420px]"
      >
        <table className="w-full text-left text-[12px]">
          <thead className="bg-[var(--aether-tonal-surface)] text-chrome-muted font-mono text-[10.5px] uppercase sticky top-0 z-10">
            <tr>
              <th aria-sort={getAriaSort('name')} className="px-4 py-2">
                <button
                  type="button"
                  onClick={() => toggleSort('name')}
                  className="inline-flex items-center font-semibold hover:text-chrome uppercase"
                >
                  {t('perf.colTask')}
                  {renderSortIcon('name')}
                </button>
              </th>
              {!compact && <th className="px-3 py-2">{t('perf.colType')}</th>}
              <th aria-sort={getAriaSort('cpu')} className="px-3 py-2 text-right">
                <button
                  type="button"
                  onClick={() => toggleSort('cpu')}
                  className="inline-flex items-center justify-end font-semibold hover:text-chrome uppercase"
                >
                  {t('perf.colCpu')}
                  {renderSortIcon('cpu')}
                </button>
              </th>
              <th aria-sort={getAriaSort('memory')} className="px-3 py-2 text-right">
                <button
                  type="button"
                  onClick={() => toggleSort('memory')}
                  className="inline-flex items-center justify-end font-semibold hover:text-chrome uppercase"
                >
                  {t('perf.colMemory')}
                  {renderSortIcon('memory')}
                </button>
              </th>
              <th className="px-4 py-2 text-right">{t('perf.colActions')}</th>
            </tr>
          </thead>
          <tbody className="divide-y divide-[var(--aether-border)]">
            {taskRows.length === 0 ? (
              <tr>
                <td
                  colSpan={compact ? 4 : 5}
                  className="px-4 py-8 text-center text-[12px] text-chrome-muted"
                >
                  {t('perf.noMatchingTasks')}
                </td>
              </tr>
            ) : (
              <>
                {topSpacerHeight > 0 && (
                  <tr aria-hidden="true">
                    <td colSpan={compact ? 4 : 5} style={{ height: topSpacerHeight, padding: 0, border: 0 }} />
                  </tr>
                )}
                {taskVirtual.visibleItems.map(({ item: row }) => {
                  if (row.kind === 'core') {
                    return <CoreProcessRow key={row.key} proc={row.proc} compact={compact} />;
                  }
                  const { tab, proc, cpuVal, memKB, tabLabel } = row.item;
                  return (
                    <TabTaskRow
                      key={row.key}
                      tabId={tab.id}
                      isHibernated={Boolean(tab.isHibernated)}
                      isSuspended={Boolean(tab.isSuspended)}
                      isPinned={Boolean(tab.isPinned)}
                      pid={proc?.pid}
                      cpuVal={cpuVal}
                      memKB={memKB}
                      maxTaskMemKB={maxTaskMemKB}
                      tabLabel={tabLabel}
                      compact={compact}
                      confirmingKill={confirmKillTabId === tab.id}
                      onActivate={handleActivateTab}
                      onToggleHibernate={handleToggleHibernate}
                      onRequestKill={handleRequestKill}
                      onCancelKill={handleCancelKill}
                      onConfirmKill={handleConfirmKill}
                      onCloseTab={handleCloseTab}
                    />
                  );
                })}
                {bottomSpacerHeight > 0 && (
                  <tr aria-hidden="true">
                    <td colSpan={compact ? 4 : 5} style={{ height: bottomSpacerHeight, padding: 0, border: 0 }} />
                  </tr>
                )}
              </>
            )}
          </tbody>
        </table>
      </div>
    </div>
  );
});
LiveTaskManager.displayName = 'LiveTaskManager';

export const PerformancePage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { t } = useI18n();

  const remoteLimiter: ResourceLimiterConfig = settings.resourceLimiter ?? DEFAULT_RESOURCE_LIMITER;
  const remoteLimiterRef = useRef<ResourceLimiterConfig>(remoteLimiter);
  remoteLimiterRef.current = remoteLimiter;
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
          .catch(() => {})
          .finally(() => {
            inFlightCountRef.current = Math.max(0, inFlightCountRef.current - 1);
          });
      }
    };
  }, [api]);

  const commitLimiter = async (patch: Partial<ResourceLimiterConfig>) => {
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
  };

  const scheduleLimiterUpdate = (patch: Partial<ResourceLimiterConfig>) => {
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
  };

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

  const anyLimiterActive =
    limiter.cpuLimitEnabled || limiter.ramLimitEnabled || limiter.networkLimitEnabled;

  return (
    <div className={`h-full overflow-y-auto bg-[var(--aether-tonal-surface-lowest)] text-chrome ${compact ? 'p-3' : 'p-8'}`}>
      <div className={`${compact ? '' : 'max-w-5xl mx-auto'} space-y-6`}>
        {/* Header */}
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h1 className="font-display text-[22px] font-bold tracking-[-0.025em] flex items-center gap-2.5">
              <span className="w-9 h-9 rounded-[12px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center shrink-0">
                <Activity className="w-4 h-4" />
              </span>
              {t('perf.title')}
            </h1>
            <p className="text-[12.5px] text-chrome-muted mt-1">{t('perf.subtitle')}</p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={trimming}
              onClick={() => void handleTrimMemory()}
              className="flex items-center gap-1.5 px-3.5 py-2 rounded-[12px] bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-[12px] font-semibold disabled:opacity-50 transition-colors"
            >
              <RefreshCw className={`w-3.5 h-3.5 text-[var(--aether-tonal-teal)] ${trimming ? 'animate-spin' : ''}`} />
              {t('limiter.trimMemory')}
            </button>
            <button
              type="button"
              onClick={() => void handleHibernateAll()}
              className="flex items-center gap-1.5 px-3.5 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 transition-opacity"
            >
              <Moon className="w-3.5 h-3.5" />
              {t('eco.hibernateNow')}
            </button>
          </div>
        </div>

        <LiveMetricsSummary
          compact={compact}
          limiter={limiter}
          ecoModeLabel={ecoModeLabelMap[settings.eco.mode]}
          backgroundFrameRate={settings.eco.backgroundFrameRate}
        />

        {/* GX+ Resource Limiter */}
        <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div>
              <h2 className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)] flex items-center gap-2">
                <Sliders className="w-3.5 h-3.5" />
                {t('limiter.title')}
                {anyLimiterActive && (
                  <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[10.5px] font-semibold normal-case">
                    {t('limiter.activeBadge')}
                  </span>
                )}
              </h2>
              <p className="text-[11.5px] text-chrome-muted mt-0.5">{t('limiter.subtitle')}</p>
            </div>
          </div>

          <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 md:grid-cols-3'}`}>
            {/* CPU Limiter */}
            <div
              className={`rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3.5 space-y-3 ${
                limiter.cpuLimitEnabled ? 'ring-2 ring-[var(--aether-tonal-indigo)]' : ''
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-[12px] font-semibold flex items-center gap-1.5">
                  <Cpu className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)]" />
                  {t('limiter.cpuLimit')}
                </span>
                <ToggleSwitch
                  ariaLabel={t('limiter.cpuLimit')}
                  checked={limiter.cpuLimitEnabled}
                  onChange={(v) => void commitLimiter({ cpuLimitEnabled: v })}
                />
              </div>
              <div className="space-y-1.5">
                <div className="flex items-center justify-between text-[11px] text-chrome-muted">
                  <span>{t('limiter.cpuCap', { percent: limiter.cpuLimitPercent })}</span>
                  <span className="font-mono tabular-nums text-[var(--aether-tonal-teal)] font-semibold">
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
                <div className="flex justify-between font-mono text-[10.5px] text-chrome-muted tabular-nums">
                  <span>10%</span>
                  <span>50%</span>
                  <span>100%</span>
                </div>
              </div>
            </div>

            {/* RAM Limiter */}
            <div
              className={`rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3.5 space-y-3 ${
                limiter.ramLimitEnabled ? 'ring-2 ring-[var(--aether-tonal-indigo)]' : ''
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-[12px] font-semibold flex items-center gap-1.5">
                  <MemoryStick className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
                  {t('limiter.ramLimit')}
                </span>
                <ToggleSwitch
                  ariaLabel={t('limiter.ramLimit')}
                  checked={limiter.ramLimitEnabled}
                  onChange={(v) => void commitLimiter({ ramLimitEnabled: v })}
                />
              </div>
              <div className="space-y-1.5">
                <div className="flex items-center justify-between text-[11px] text-chrome-muted">
                  <span>{t('limiter.ramCap', { mb: limiter.ramLimitMb })}</span>
                  <span className="font-mono tabular-nums text-[var(--aether-tonal-teal)] font-semibold">
                    {formatMB(limiter.ramLimitMb)}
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
                <div className="flex items-center justify-between gap-2 pt-1 text-[11px] text-chrome-muted">
                  <span className="leading-snug">{t('limiter.ramHardLimit')}</span>
                  <ToggleSwitch
                    ariaLabel={t('limiter.ramHardLimit')}
                    checked={limiter.ramHardLimit}
                    disabled={!limiter.ramLimitEnabled}
                    onChange={(v) => void commitLimiter({ ramHardLimit: v })}
                  />
                </div>
              </div>
            </div>

            {/* Network Limiter */}
            <div
              className={`rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3.5 space-y-3 ${
                limiter.networkLimitEnabled ? 'ring-2 ring-[var(--aether-tonal-indigo)]' : ''
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-[12px] font-semibold flex items-center gap-1.5">
                  <Network className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
                  {t('limiter.networkLimit')}
                </span>
                <ToggleSwitch
                  ariaLabel={t('limiter.networkLimit')}
                  checked={limiter.networkLimitEnabled}
                  onChange={(v) => void commitLimiter({ networkLimitEnabled: v })}
                />
              </div>
              <div className="grid grid-cols-2 gap-2 text-[11px]">
                <label className="space-y-1">
                  <span className="text-chrome-muted block truncate">
                    {t('limiter.downloadCap')}
                  </span>
                  <div className="flex items-center gap-1">
                    <input
                      type="number"
                      min={0}
                      step={64}
                      disabled={!limiter.networkLimitEnabled}
                      value={limiter.networkDownloadKbps > 0 ? limiter.networkDownloadKbps : ''}
                      placeholder={t('limiter.unlimited')}
                      onChange={(e) => {
                        const raw = e.target.value.trim();
                        scheduleLimiterUpdate({
                          networkDownloadKbps:
                            raw === '' ? 0 : Math.max(0, Math.floor(Number(raw) || 0)),
                        });
                      }}
                      className="w-full min-w-0 px-2 py-1 rounded-[10px] bg-[var(--aether-tonal-surface)] border border-transparent focus:border-accent text-[12px] font-mono outline-none disabled:opacity-40"
                    />
                    <span className="text-[11px] text-chrome-muted shrink-0">
                      {t('perf.kbpsUnit')}
                    </span>
                  </div>
                </label>
                <label className="space-y-1">
                  <span className="text-chrome-muted block truncate">{t('limiter.uploadCap')}</span>
                  <div className="flex items-center gap-1">
                    <input
                      type="number"
                      min={0}
                      step={64}
                      disabled={!limiter.networkLimitEnabled}
                      value={limiter.networkUploadKbps > 0 ? limiter.networkUploadKbps : ''}
                      placeholder={t('limiter.unlimited')}
                      onChange={(e) => {
                        const raw = e.target.value.trim();
                        scheduleLimiterUpdate({
                          networkUploadKbps:
                            raw === '' ? 0 : Math.max(0, Math.floor(Number(raw) || 0)),
                        });
                      }}
                      className="w-full min-w-0 px-2 py-1 rounded-[10px] bg-[var(--aether-tonal-surface)] border border-transparent focus:border-accent text-[12px] font-mono outline-none disabled:opacity-40"
                    />
                    <span className="text-[11px] text-chrome-muted shrink-0">
                      {t('perf.kbpsUnit')}
                    </span>
                  </div>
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
                      void commitLimiter({
                        networkDownloadKbps: preset.down,
                        networkUploadKbps: preset.up,
                      })
                    }
                    className="px-2 py-0.5 rounded-[8px] bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-[11px] font-mono text-chrome-muted hover:text-chrome disabled:opacity-40"
                  >
                    {preset.label}
                  </button>
                ))}
              </div>
            </div>
          </div>
        </div>

        {/* Eco Profile Switcher */}
        <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 space-y-4">
          <h2 className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
            {t('perf.policyTitle')}
          </h2>
          <div className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-2 sm:grid-cols-4'}`}>
            {ecoModes.map((m) => (
              <button
                key={m.mode}
                type="button"
                aria-pressed={settings.eco.mode === m.mode}
                onClick={() => void runPerfIpc(() => api.performance.setEcoMode(m.mode))}
                className={`p-3.5 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-left transition-colors ${
                  settings.eco.mode === m.mode
                    ? 'ring-2 ring-[var(--aether-tonal-indigo)]'
                    : 'hover:bg-[var(--aether-tonal-surface)]'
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

          <div
            className={`grid gap-3 pt-2 border-t border-[var(--aether-border)] text-[12px] ${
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
                className="px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px]"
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

        {/* Live Task Manager Table */}
        <LiveTaskManager
          compact={compact}
          runPerfIpc={runPerfIpc}
          onKillTabProcess={handleKillTabProcess}
        />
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
  <div className="p-5 rounded-[18px] bg-[var(--aether-tonal-surface-low)] space-y-1.5">
    <div className="flex items-center justify-between font-mono text-[10.5px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
      <span className="truncate">{label}</span>
      {icon}
    </div>
    <div className="flex items-baseline gap-2">
      <div className="font-display text-[24px] font-bold tabular-nums text-[var(--aether-tonal-indigo)] leading-none truncate">
        {value}
      </div>
      {badge && (
        <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono text-[10.5px] font-semibold shrink-0">
          {badge}
        </span>
      )}
    </div>
    <div className="text-[11px] text-chrome-muted truncate">{sub}</div>
  </div>
);
