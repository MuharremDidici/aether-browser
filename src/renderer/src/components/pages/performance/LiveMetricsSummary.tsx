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

const MetricCell: React.FC<{
  icon: React.ReactNode;
  label: string;
  value: string;
  sub: string;
  badge?: string;
}> = ({ icon, label, value, sub, badge }) => (
  <div className="p-4 sm:p-5 space-y-1.5 min-w-0">
    <div className="flex items-center justify-between gap-2 text-caption font-medium text-chrome-secondary">
      <span className="truncate">{label}</span>
      {icon}
    </div>
    <div className="flex items-baseline gap-2 min-w-0">
      <div className="font-display text-heading font-bold tabular-nums text-tonal-indigo leading-none truncate">
        {value}
      </div>
      {badge && (
        <span className="px-2 py-0.5 rounded-ae-sm bg-tonal-teal-soft text-tonal-on-teal-soft text-micro font-semibold shrink-0">
          {badge}
        </span>
      )}
    </div>
    <div className="text-micro text-chrome-muted tabular-nums truncate">{sub}</div>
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
  const rawGpuProcessCpu = extMetrics
    ? (extMetrics.gpuProcessCpuPercent ?? extMetrics.gpuCpuPercent)
    : undefined;
  const gpuProcessCpu =
    typeof rawGpuProcessCpu === 'number' && Number.isFinite(rawGpuProcessCpu)
      ? rawGpuProcessCpu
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
    <div className="space-y-3">
      {/* Unified tonal telemetry strip (4 core KPIs + aligned live sparklines, depth <= 1) */}
      <section className="rounded-ae-2xl bg-tonal-surface-low overflow-hidden">
        <div
          className={`grid divide-y divide-[var(--aether-border)] ${
            compact
              ? 'grid-cols-1'
              : 'grid-cols-2 sm:grid-cols-4 sm:divide-y-0 sm:divide-x'
          }`}
        >
          <MetricCell
            icon={<Cpu className="w-4 h-4 text-accent shrink-0" />}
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
          <MetricCell
            icon={<MemoryStick className="w-4 h-4 text-status-info-fg shrink-0" />}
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
          <MetricCell
            icon={<Moon className="w-4 h-4 text-status-warning-fg shrink-0" />}
            label={t('perf.estRamSaved')}
            value={formatMB(estimatedRamSaved)}
            sub={`${metrics?.hibernatedTabCount ?? 0} ${t('eco.sleeping')}`}
          />
          <MetricCell
            icon={<Leaf className="w-4 h-4 text-status-success-fg shrink-0" />}
            label={t('perf.ecoProfile')}
            value={ecoModeLabel}
            sub={`${backgroundFrameRate} FPS`}
          />
        </div>

        {/* Aligned Live SVG Sparklines */}
        <div
          className={`border-t border-[var(--aether-border)] grid divide-y divide-[var(--aether-border)] ${
            compact ? 'grid-cols-1' : 'grid-cols-2 sm:divide-y-0 sm:divide-x'
          }`}
        >
          <div className="px-4 sm:px-5 py-3 space-y-1.5">
            <div className="flex items-center justify-between text-micro tabular-nums">
              <span className="inline-flex items-center gap-1.5 text-chrome-secondary font-medium">
                <Activity className="w-3.5 h-3.5 text-tonal-indigo shrink-0" />
                {t('perf.liveTelemetry')} · {t('perf.colCpu')}
              </span>
              <span className="font-mono font-semibold text-tonal-indigo">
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
              <div className="h-9 flex items-center text-micro text-chrome-muted/70" aria-hidden="true">
                —
              </div>
            )}
          </div>
          <div className="px-4 sm:px-5 py-3 space-y-1.5">
            <div className="flex items-center justify-between text-micro tabular-nums">
              <span className="inline-flex items-center gap-1.5 text-chrome-secondary font-medium">
                <MemoryStick className="w-3.5 h-3.5 text-tonal-teal shrink-0" />
                {t('perf.colMemory')}
              </span>
              <span className="font-mono font-semibold text-tonal-teal">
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
              <div className="h-9 flex items-center text-micro text-chrome-muted/70" aria-hidden="true">
                —
              </div>
            )}
          </div>
        </div>
      </section>

      {/* Compact single-row GPU & Savings summary strip */}
      <div className="rounded-ae-xl bg-tonal-surface-low px-4 sm:px-5 py-3 flex flex-wrap items-center justify-between gap-x-6 gap-y-2 text-caption">
        <div className="flex items-center gap-2 min-w-0">
          <Gauge className="w-3.5 h-3.5 text-tonal-teal shrink-0" />
          <span className="font-medium text-chrome-secondary shrink-0">{t('perf.gpuAdapter')}</span>
          <span className="font-mono text-micro text-chrome truncate max-w-[280px]">
            {gpuAdapterDisplay}
          </span>
        </div>
        <div className="flex flex-wrap items-center gap-x-5 gap-y-1.5 text-micro tabular-nums">
          <span className="inline-flex items-baseline gap-1.5">
            <span className="text-chrome-muted">{t('perf.gpuVram')}</span>
            <strong className="font-mono font-semibold text-tonal-indigo">{gpuVramDisplay}</strong>
            {metrics && gpuVramMB !== null && metrics.gpuMemoryMB > 0 && (
              <span className="font-mono text-chrome-muted">
                (GPU: {formatMB(metrics.gpuMemoryMB)})
              </span>
            )}
          </span>
          <span className="inline-flex items-baseline gap-1.5">
            <span className="text-chrome-muted">{t('perf.gpuUsage')}</span>
            <strong className="font-mono font-semibold text-tonal-teal">{gpuUsageDisplay}</strong>
          </span>
          <span className="inline-flex items-baseline gap-1.5">
            <span className="text-chrome-muted">{t('perf.gpuProcessCpu')}</span>
            <strong className="font-mono font-semibold text-chrome">
              {gpuProcessCpu !== null ? `${gpuProcessCpu.toFixed(1)}%` : '—'}
            </strong>
          </span>
        </div>
      </div>
    </div>
  );
});
LiveMetricsSummary.displayName = 'LiveMetricsSummary';
