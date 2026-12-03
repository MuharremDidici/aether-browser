import React, { useRef, useState } from 'react';
import {
  Activity,
  Cpu,
  Flame,
  Gauge,
  Leaf,
  MemoryStick,
  Moon,
  Sparkles,
  Wifi,
  X,
  Zap,
} from 'lucide-react';
import type { EcoMode, ResourceLimiterConfig } from '@shared/types';
import {
  useMetrics,
  useOverlay,
  useSettings,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { useFocusTrap } from '../../hooks/useFocusTrap';
import { formatMB } from '../../utils/format';

const ECO_PROFILES: {
  mode: EcoMode;
  icon: React.ReactNode;
  accent: string;
}[] = [
  {
    mode: 'performance',
    icon: <Flame className="w-4 h-4 text-[var(--aether-info-fg)]" />,
    accent: 'border-accent bg-[var(--aether-info-bg)]',
  },
  {
    mode: 'balanced',
    icon: <Gauge className="w-4 h-4 text-accent" />,
    accent: 'border-accent bg-accent-soft',
  },
  {
    mode: 'eco',
    icon: <Leaf className="w-4 h-4 text-[var(--aether-success-fg)]" />,
    accent: 'border-accent bg-[var(--aether-success-bg)]',
  },
  {
    mode: 'ultra-eco',
    icon: <Zap className="w-4 h-4 text-[var(--aether-warning-fg)]" />,
    accent: 'border-accent bg-[var(--aether-warning-bg)]',
  },
];

const NET_PRESETS: { label: string; downKbps: number; upKbps: number }[] = [
  { label: '∞', downKbps: 0, upKbps: 0 },
  { label: '10 MB/s', downKbps: 10240, upKbps: 5120 },
  { label: '2 MB/s', downKbps: 2048, upKbps: 1024 },
  { label: '512 KB/s', downKbps: 512, upKbps: 256 },
];

export const EcoPopover: React.FC = () => {
  const { api, settings } = useSettings();
  const { metrics } = useMetrics();
  const { showToast } = useToast();
  const { activePopover, setActivePopover } = useOverlay();
  const { openInternalPage } = useTabsCore();
  const { t } = useI18n();
  const [trimming, setTrimming] = useState(false);
  const dialogRef = useRef<HTMLDivElement>(null);

  useFocusTrap(activePopover === 'eco', dialogRef, {
    onEscape: () => setActivePopover('none'),
  });

  if (activePopover !== 'eco') return null;

  const limiter = settings.resourceLimiter;

  const updateLimiter = async (patch: Partial<ResourceLimiterConfig>) => {
    try {
      await api.performance.updateLimiter(patch);
    } catch {
      showToast(t('limiter.title'), 'error');
    }
  };

  const handleTrimMemory = async () => {
    setTrimming(true);
    try {
      const res = await api.performance.trimMemory();
      const mb = Math.max(0, Math.round(res?.freedMB ?? 0));
      showToast(t('limiter.memoryTrimmed', { mb }), 'success');
    } catch {
      showToast(t('limiter.trimMemory'), 'error');
    } finally {
      setTrimming(false);
    }
  };

  const ecoLabels: Record<EcoMode, { label: string; desc: string }> = {
    performance: { label: t('eco.performance'), desc: t('eco.performanceDesc') },
    balanced: { label: t('eco.balanced'), desc: t('eco.balancedDesc') },
    eco: { label: t('eco.eco'), desc: t('eco.ecoDesc') },
    'ultra-eco': { label: t('eco.ultraEco'), desc: t('eco.ultraEcoDesc') },
  };

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('eco.title')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover fixed top-[calc(var(--aether-chrome-top)+2px)] right-2 sm:right-16 w-[340px] max-w-[calc(100vw-16px)] max-h-[calc(100vh-100px)] overflow-y-auto rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Cpu className="w-4 h-4 text-[var(--aether-success-fg)]" />
            <span className="text-[14px] font-semibold">{t('eco.title')}</span>
          </div>
          <div className="flex items-center gap-1.5">
            <span className="text-[11px] font-mono text-[var(--aether-success-fg)] tabular-nums">
              {metrics ? `${metrics.totalCpuPercent.toFixed(1)}% CPU` : '—'}
            </span>
            <button
              type="button"
              aria-label={t('common.close')}
              onClick={() => setActivePopover('none')}
              className="btn-ghost w-7 h-7"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        {/* Live telemetry bar */}
        <div className="grid grid-cols-3 gap-1.5 text-center">
          <div className="rounded-xl bg-chrome-bg border border-chrome p-2">
            <div className="text-[13px] font-bold tabular-nums">
              {metrics ? formatMB(metrics.totalMemoryMB) : '—'}
            </div>
            <div className="text-[10px] text-chrome-muted">{t('eco.ramUsed')}</div>
          </div>
          <div className="rounded-xl bg-chrome-bg border border-chrome p-2">
            <div className="text-[13px] font-bold text-[var(--aether-success-fg)] tabular-nums">
              {metrics ? formatMB(metrics.estimatedMemorySavedMB) : '0 MB'}
            </div>
            <div className="text-[10px] text-chrome-muted">{t('eco.ramSaved')}</div>
          </div>
          <div className="rounded-xl bg-chrome-bg border border-chrome p-2">
            <div className="text-[13px] font-bold text-[var(--aether-warning-fg)] tabular-nums">
              {metrics?.hibernatedTabCount ?? 0}
            </div>
            <div className="text-[10px] text-chrome-muted">{t('eco.sleeping')}</div>
          </div>
        </div>

        {/* 4 Eco Mode profile cards */}
        <div className="grid grid-cols-2 gap-1.5">
          {ECO_PROFILES.map((p) => {
            const active = settings.eco.mode === p.mode;
            return (
              <button
                key={p.mode}
                type="button"
                onClick={() => api.performance.setEcoMode(p.mode)}
                className={`flex items-start gap-2 px-2.5 py-2 rounded-xl border text-left transition-colors ${
                  active
                    ? p.accent
                    : 'border-chrome bg-chrome-bg hover:bg-chrome-hover'
                }`}
              >
                <span className="mt-0.5 shrink-0">{p.icon}</span>
                <div className="min-w-0 flex-1">
                  <div className="text-[11px] font-semibold truncate">{ecoLabels[p.mode].label}</div>
                  <div className="text-[9px] text-chrome-muted line-clamp-2 leading-tight mt-0.5">
                    {ecoLabels[p.mode].desc}
                  </div>
                </div>
              </button>
            );
          })}
        </div>

        {/* GX+ Resource Limiter Controls */}
        <div className="rounded-xl bg-chrome-bg border border-chrome p-3 space-y-2.5">
          <div className="flex items-center justify-between">
            <span className="text-[11px] font-semibold uppercase tracking-wider text-chrome-muted">
              {t('limiter.title')}
            </span>
            {(limiter.cpuLimitEnabled || limiter.ramLimitEnabled || limiter.networkLimitEnabled) && (
              <span className="text-[9px] font-semibold px-1.5 py-0.5 rounded bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]">
                {t('limiter.activeBadge')}
              </span>
            )}
          </div>

          {/* CPU Cap */}
          <div className="space-y-1">
            <div className="flex items-center justify-between text-[11px]">
              <label className="flex items-center gap-1.5 cursor-pointer">
                <input
                  type="checkbox"
                  checked={limiter.cpuLimitEnabled}
                  onChange={(e) => updateLimiter({ cpuLimitEnabled: e.target.checked })}
                  className="accent-[var(--aether-accent)]"
                />
                <Cpu className="w-3 h-3 text-[var(--aether-info-fg)]" />
                <span>{t('limiter.cpuLimit')}</span>
              </label>
              <span className="font-mono text-chrome-muted tabular-nums">
                {limiter.cpuLimitPercent}%
              </span>
            </div>
            <input
              type="range"
              min={10}
              max={100}
              step={5}
              aria-label={t('limiter.cpuLimit')}
              value={limiter.cpuLimitPercent}
              onChange={(e) =>
                updateLimiter({ cpuLimitEnabled: true, cpuLimitPercent: Number(e.target.value) })
              }
              className="w-full accent-[var(--aether-accent)] h-1.5"
            />
          </div>

          {/* RAM Cap */}
          <div className="space-y-1">
            <div className="flex items-center justify-between text-[11px]">
              <label className="flex items-center gap-1.5 cursor-pointer">
                <input
                  type="checkbox"
                  checked={limiter.ramLimitEnabled}
                  onChange={(e) => updateLimiter({ ramLimitEnabled: e.target.checked })}
                  className="accent-[var(--aether-accent)]"
                />
                <MemoryStick className="w-3 h-3 text-[var(--aether-success-fg)]" />
                <span>{t('limiter.ramLimit')}</span>
              </label>
              <span className="font-mono text-chrome-muted tabular-nums">
                {(limiter.ramLimitMb / 1024).toFixed(1)} GB
              </span>
            </div>
            <input
              type="range"
              min={256}
              max={16384}
              step={256}
              aria-label={t('limiter.ramLimit')}
              value={Math.min(16384, Math.max(256, limiter.ramLimitMb))}
              onChange={(e) =>
                updateLimiter({ ramLimitEnabled: true, ramLimitMb: Number(e.target.value) })
              }
              className="w-full accent-[var(--aether-accent)] h-1.5"
            />
          </div>

          {/* Network Throttle Presets */}
          <div className="space-y-1">
            <div className="flex items-center gap-1.5 text-[11px]">
              <Wifi className="w-3 h-3 text-accent" />
              <span>{t('limiter.networkLimit')}</span>
            </div>
            <div className="grid grid-cols-4 gap-1">
              {NET_PRESETS.map((preset) => {
                const isSelected =
                  preset.downKbps === 0
                    ? !limiter.networkLimitEnabled || limiter.networkDownloadKbps === 0
                    : limiter.networkLimitEnabled &&
                      limiter.networkDownloadKbps === preset.downKbps;
                return (
                  <button
                    key={preset.label}
                    type="button"
                    onClick={() =>
                      updateLimiter({
                        networkLimitEnabled: preset.downKbps > 0,
                        networkDownloadKbps: preset.downKbps,
                        networkUploadKbps: preset.upKbps,
                      })
                    }
                    className={`py-1 rounded-lg text-[10px] font-semibold border transition-colors ${
                      isSelected
                        ? 'bg-accent text-[var(--aether-accent-fg)] border-accent'
                        : 'bg-chrome-surface border-chrome text-chrome-muted hover:text-chrome'
                    }`}
                  >
                    {preset.downKbps === 0 ? t('limiter.unlimited') : preset.label}
                  </button>
                );
              })}
            </div>
          </div>
        </div>

        {/* Action Row: Trim Memory + Hibernate Inactive Tabs */}
        <div className="grid grid-cols-2 gap-1.5">
          <button
            type="button"
            disabled={trimming}
            onClick={handleTrimMemory}
            className="flex items-center justify-center gap-1.5 py-2 px-2 rounded-xl bg-chrome-bg border border-chrome hover:border-accent text-[11px] font-semibold text-chrome disabled:opacity-50"
          >
            <Sparkles className="w-3.5 h-3.5 text-[var(--aether-success-fg)] shrink-0" />
            <span className="truncate">{t('limiter.trimMemory')}</span>
          </button>
          <button
            type="button"
            onClick={async () => {
              const count = await api.tabs.hibernateInactive();
              showToast(
                count > 0 ? `${count} ${t('tabs.hibernated')}` : t('eco.hibernateNow'),
                'success'
              );
              setActivePopover('none');
            }}
            className="flex items-center justify-center gap-1.5 py-2 px-2 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[11px] font-semibold hover:opacity-90"
          >
            <Moon className="w-3.5 h-3.5 shrink-0" />
            <span className="truncate">{t('tabs.sleepIdle')}</span>
          </button>
        </div>

        <button
          type="button"
          onClick={() => openInternalPage('performance')}
          className="w-full flex items-center justify-center gap-1.5 py-1.5 rounded-lg bg-chrome-elevated hover:bg-chrome-hover text-[12px] text-chrome"
        >
          <Activity className="w-3.5 h-3.5" />
          {t('eco.openTaskManager')}
        </button>
      </div>
    </div>
  );
};
