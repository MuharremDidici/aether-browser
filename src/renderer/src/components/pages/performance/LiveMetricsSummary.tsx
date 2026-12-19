import React, { useEffect, useMemo, useState } from 'react';
import { Activity, Cpu, Gauge, Leaf, MemoryStick, Moon } from 'lucide-react';
import type { ResourceLimiterConfig } from '@shared/types';
import { useMetrics } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { formatMB } from '../../../utils/format';
import {
  MAX_SPARKLINE_SAMPLES,
  buildSparklineArea,
  buildSparklinePoints,
  type ExtendedSystemMetrics,
  type TelemetrySample,
} from './perfUtils';

const MetricCard: React.FC<{
  icon: React.ReactNode;
  label: string;
  value: string;
  sub: string;
  badge?: string;
}> = ({ icon, label, value, sub, badge }) => (
  <div className="p-5 rounded-r-2xl bg-[var(--aether-tonal-surface-low)] space-y-1.5">
    <div className="flex items-center justify-between font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
      <span className="truncate">{label}</span>
      {icon}
    </div>
    <div className="flex items-baseline gap-2">
      <div className="font-display text-[24px] font-bold tabular-nums text-[var(--aether-tonal-indigo)] leading-none truncate">
        {value}
      </div>
      {badge && (
        <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono text-[11px] font-semibold shrink-0">
          {badge}
        </span>
      )}
    </div>
    <div className="text-[11px] text-chrome-muted truncate">{sub}</div>
  </div>
);

export const LiveMetricsSummary: React.FC<{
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
      <div className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-5 space-y-3.5">
        <div className="flex flex-wrap items-center justify-between gap-2 text-[12px]">
          <span className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)] flex items-center gap-1.5">
            <Gauge className="w-3.5 h-3.5 shrink-0" />
            {t('perf.gpuAdapter')}
          </span>
          <span className="px-2.5 py-0.5 rounded-full bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-[11px] font-mono text-chrome-secondary truncate max-w-full">
            {gpuAdapterDisplay}
          </span>
        </div>
        <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-3'}`}>
          <div className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] px-3.5 py-3 space-y-0.5">
            <div className="text-[11px] text-chrome-muted">{t('perf.gpuVram')}</div>
            <div className="font-display text-[17px] font-bold tabular-nums text-[var(--aether-tonal-indigo)]">
              {gpuVramDisplay}
            </div>
            {metrics && gpuVramMB !== null && metrics.gpuMemoryMB > 0 && (
              <div className="text-[11px] font-mono text-chrome-muted tabular-nums">
                GPU: {formatMB(metrics.gpuMemoryMB)}
              </div>
            )}
          </div>
          <div className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] px-3.5 py-3 space-y-0.5">
            <div className="text-[11px] text-chrome-muted">{t('perf.gpuUsage')}</div>
            <div className="font-display text-[17px] font-bold tabular-nums text-[var(--aether-tonal-teal)]">
              {gpuUsageDisplay}
            </div>
          </div>
          <div className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] px-3.5 py-3 space-y-0.5">
            <div className="text-[11px] text-chrome-muted">{t('perf.gpuProcessCpu')}</div>
            <div className="font-display text-[17px] font-bold tabular-nums text-chrome">
              {gpuProcessCpu !== null ? `${gpuProcessCpu.toFixed(1)}%` : '—'}
            </div>
          </div>
        </div>
      </div>

      {/* Zero-Overhead Live SVG CPU / RAM Sparkline History (fixed-height placeholder when warming up) */}
      <div className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-5 space-y-3">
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
          <div className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] p-3.5 space-y-1.5">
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
          <div className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] p-3.5 space-y-1.5">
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
