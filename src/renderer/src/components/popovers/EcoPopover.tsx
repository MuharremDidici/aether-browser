import React, { useEffect, useRef, useState } from 'react';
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
  Zap,
} from 'lucide-react';
import type { EcoMode, ResourceLimiterConfig } from '@shared/types';
import {
  useApi,
  useMetrics,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { formatMB } from '../../utils/format';
import { AnchoredPopover } from '../AnchoredPopover';
import { Checkbox } from '../Checkbox';
import {
  ariaLabelButtonSelector,
  popoverTriggerSelector,
  usePopoverAnchorRect,
} from './usePopoverAnchor';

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
    accent: 'border-[var(--aether-success-border)] bg-[var(--aether-success-bg)]',
  },
  {
    mode: 'ultra-eco',
    icon: <Zap className="w-4 h-4 text-[var(--aether-warning-fg)]" />,
    accent: 'border-[var(--aether-warning-border)] bg-[var(--aether-warning-bg)]',
  },
];

const NET_PRESETS: { label: string; downKbps: number; upKbps: number }[] = [
  { label: '∞', downKbps: 0, upKbps: 0 },
  { label: '10 MB/s', downKbps: 10240, upKbps: 5120 },
  { label: '2 MB/s', downKbps: 2048, upKbps: 1024 },
  { label: '512 KB/s', downKbps: 512, upKbps: 256 },
];

export const EcoPopover: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { metrics } = useMetrics();
  const { showToast } = useToast();
  const { activePopover, setActivePopover } = useOverlayCore();
  const { openInternalPage } = useTabsCore();
  const { t } = useI18n();

  const limiter = settings.resourceLimiter;
  const [trimming, setTrimming] = useState(false);
  const [cpuDraft, setCpuDraft] = useState(limiter.cpuLimitPercent);
  const [ramDraft, setRamDraft] = useState(
    Math.min(16384, Math.max(256, limiter.ramLimitMb))
  );

  const cpuTimerRef = useRef<number | null>(null);
  const ramTimerRef = useRef<number | null>(null);
  const pendingCpuRef = useRef<number | null>(null);
  const pendingRamRef = useRef<number | null>(null);
  const apiRef = useRef(api);
  apiRef.current = api;

  const isOpen = activePopover === 'eco';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    popoverTriggerSelector('eco'),
    ariaLabelButtonSelector(t('eco.title')),
    ariaLabelButtonSelector(t('controlCenter.title')),
    ariaLabelButtonSelector(t('toolbar.moreTools')),
  ]);

  useEffect(() => {
    setCpuDraft(limiter.cpuLimitPercent);
  }, [limiter.cpuLimitPercent]);

  useEffect(() => {
    setRamDraft(Math.min(16384, Math.max(256, limiter.ramLimitMb)));
  }, [limiter.ramLimitMb]);

  useEffect(() => {
    const flushPendingDrafts = () => {
      if (cpuTimerRef.current !== null) {
        window.clearTimeout(cpuTimerRef.current);
        cpuTimerRef.current = null;
      }
      if (ramTimerRef.current !== null) {
        window.clearTimeout(ramTimerRef.current);
        ramTimerRef.current = null;
      }
      const patch: Partial<ResourceLimiterConfig> = {};
      if (pendingCpuRef.current !== null) {
        patch.cpuLimitEnabled = true;
        patch.cpuLimitPercent = pendingCpuRef.current;
        pendingCpuRef.current = null;
      }
      if (pendingRamRef.current !== null) {
        patch.ramLimitEnabled = true;
        patch.ramLimitMb = pendingRamRef.current;
        pendingRamRef.current = null;
      }
      if (Object.keys(patch).length > 0) {
        void apiRef.current.performance.updateLimiter(patch).catch(() => {});
      }
    };

    if (!isOpen) {
      flushPendingDrafts();
      return;
    }
    return flushPendingDrafts;
  }, [isOpen]);

  if (!isOpen) return null;

  const updateLimiter = async (patch: Partial<ResourceLimiterConfig>) => {
    try {
      await api.performance.updateLimiter(patch);
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleCpuSliderChange = (value: number) => {
    setCpuDraft(value);
    pendingCpuRef.current = value;
    if (cpuTimerRef.current !== null) window.clearTimeout(cpuTimerRef.current);
    cpuTimerRef.current = window.setTimeout(() => {
      cpuTimerRef.current = null;
      pendingCpuRef.current = null;
      void updateLimiter({ cpuLimitEnabled: true, cpuLimitPercent: value });
    }, 150);
  };

  const handleRamSliderChange = (value: number) => {
    setRamDraft(value);
    pendingRamRef.current = value;
    if (ramTimerRef.current !== null) window.clearTimeout(ramTimerRef.current);
    ramTimerRef.current = window.setTimeout(() => {
      ramTimerRef.current = null;
      pendingRamRef.current = null;
      void updateLimiter({ ramLimitEnabled: true, ramLimitMb: value });
    }, 150);
  };

  const handleSetEcoMode = async (mode: EcoMode) => {
    try {
      await api.performance.setEcoMode(mode);
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleTrimMemory = async () => {
    setTrimming(true);
    try {
      const res = await api.performance.trimMemory();
      const mb = Math.max(0, Math.round(res?.freedMB ?? 0));
      showToast(t('limiter.memoryTrimmed', { mb }), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setTrimming(false);
    }
  };

  const handleHibernateInactive = async () => {
    try {
      const count = await api.tabs.hibernateInactive();
      showToast(`${count} ${t('tabs.hibernated')}`, count > 0 ? 'success' : 'info');
      setActivePopover('none');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const ecoLabels: Record<EcoMode, { label: string; desc: string }> = {
    performance: { label: t('eco.performance'), desc: t('eco.performanceDesc') },
    balanced: { label: t('eco.balanced'), desc: t('eco.balancedDesc') },
    eco: { label: t('eco.eco'), desc: t('eco.ecoDesc') },
    'ultra-eco': { label: t('eco.ultraEco'), desc: t('eco.ultraEcoDesc') },
  };

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => setActivePopover('none')}
      ariaLabel={t('eco.title')}
      anchorRect={anchorRect}
      align="end"
      widthClassName="w-[356px] max-w-[calc(100vw-16px)]"
      closeLabel={t('common.close')}
      icon={
        <div className="w-7 h-7 rounded-lg bg-[var(--aether-success-bg)] border border-[var(--aether-success-border)] text-[var(--aether-success-fg)] flex items-center justify-center">
          <Cpu className="w-3.5 h-3.5" />
        </div>
      }
      title={t('eco.title')}
      headerExtra={
        <span className="aether-badge bg-chrome-bg border border-chrome text-chrome-secondary font-mono mr-1">
          {metrics ? `${metrics.totalCpuPercent.toFixed(1)}% ${t('perf.colCpu')}` : '—'}
        </span>
      }
      footer={
        <div className="space-y-2">
          <div className="grid grid-cols-2 gap-1.5">
            <button
              type="button"
              disabled={trimming}
              onClick={() => void handleTrimMemory()}
              className="aether-btn-secondary py-1.5 px-2.5 text-[11.5px]"
            >
              <Sparkles className="w-3.5 h-3.5 text-[var(--aether-success-fg)] shrink-0" />
              <span className="truncate">{t('limiter.trimMemory')}</span>
            </button>
            <button
              type="button"
              onClick={() => void handleHibernateInactive()}
              className="aether-btn-primary py-1.5 px-2.5 text-[11.5px]"
            >
              <Moon className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{t('tabs.sleepIdle')}</span>
            </button>
          </div>
          <button
            type="button"
            onClick={() => void openInternalPage('performance')}
            className="w-full flex items-center justify-center gap-1.5 py-1 rounded-lg text-[11.5px] font-medium text-chrome-muted hover:text-accent hover:bg-chrome-hover transition-colors"
          >
            <Activity className="w-3.5 h-3.5" />
            {t('eco.openTaskManager')}
          </button>
        </div>
      }
    >
      <div className="p-3.5 space-y-3">
        {/* Live Telemetry Bar */}
        <div className="grid grid-cols-3 divide-x divide-[var(--aether-border)] rounded-xl bg-chrome-bg border border-chrome overflow-hidden text-center">
          <div className="py-2.5 px-2">
            <div className="text-[13.5px] font-bold text-chrome tabular-nums">
              {metrics ? formatMB(metrics.totalMemoryMB) : '—'}
            </div>
            <div className="text-[10.5px] text-chrome-muted truncate mt-0.5">{t('eco.ramUsed')}</div>
          </div>
          <div className="py-2.5 px-2">
            <div className="text-[13.5px] font-bold text-[var(--aether-success-fg)] tabular-nums">
              {metrics ? formatMB(metrics.estimatedMemorySavedMB) : formatMB(0)}
            </div>
            <div className="text-[10.5px] text-chrome-muted truncate mt-0.5">{t('eco.ramSaved')}</div>
          </div>
          <div className="py-2.5 px-2">
            <div className="text-[13.5px] font-bold text-chrome tabular-nums">
              {metrics?.hibernatedTabCount ?? 0}
            </div>
            <div className="text-[10.5px] text-chrome-muted truncate mt-0.5">{t('eco.sleeping')}</div>
          </div>
        </div>

        {/* 4 Eco Mode Profile Cards */}
        <div className="grid grid-cols-2 gap-1.5">
          {ECO_PROFILES.map((p) => {
            const active = settings.eco.mode === p.mode;
            return (
              <button
                key={p.mode}
                type="button"
                aria-pressed={active}
                onClick={() => void handleSetEcoMode(p.mode)}
                className={`flex items-start gap-2 px-2.5 py-2.5 rounded-xl border text-left transition-colors ${
                  active
                    ? p.accent
                    : 'border-chrome bg-chrome-bg hover:bg-chrome-hover hover:border-chrome-strong'
                }`}
              >
                <span className="mt-0.5 shrink-0">{p.icon}</span>
                <div className="min-w-0 flex-1">
                  <div className="text-[12px] font-semibold truncate text-chrome">
                    {ecoLabels[p.mode].label}
                  </div>
                  <div className="text-[10.5px] text-chrome-muted line-clamp-2 leading-snug mt-0.5">
                    {ecoLabels[p.mode].desc}
                  </div>
                </div>
              </button>
            );
          })}
        </div>

        {/* Resource Limiter Controls */}
        <div className="rounded-xl bg-chrome-bg border border-chrome p-3 space-y-3">
          <div className="flex items-center justify-between gap-2">
            <span className="aether-section-label">{t('limiter.title')}</span>
            {(limiter.cpuLimitEnabled || limiter.ramLimitEnabled || limiter.networkLimitEnabled) && (
              <span className="aether-badge bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]">
                {t('limiter.activeBadge')}
              </span>
            )}
          </div>

          {/* CPU Cap */}
          <div className="space-y-1.5">
            <div className="flex items-center justify-between text-[11.5px]">
              <Checkbox
                checked={limiter.cpuLimitEnabled}
                onChange={(checked) => {
                  if (cpuTimerRef.current !== null) {
                    window.clearTimeout(cpuTimerRef.current);
                    cpuTimerRef.current = null;
                  }
                  pendingCpuRef.current = null;
                  void updateLimiter({ cpuLimitEnabled: checked });
                }}
                label={
                  <span className="inline-flex items-center gap-1.5">
                    <Cpu className="w-3.5 h-3.5 text-[var(--aether-info-fg)]" />
                    <span>{t('limiter.cpuLimit')}</span>
                  </span>
                }
              />
              <span
                className={`font-mono tabular-nums text-[11px] font-semibold ${
                  limiter.cpuLimitEnabled ? 'text-chrome' : 'text-chrome-muted'
                }`}
              >
                {cpuDraft}%
              </span>
            </div>
            <input
              type="range"
              min={10}
              max={100}
              step={5}
              aria-label={t('limiter.cpuLimit')}
              value={cpuDraft}
              onChange={(e) => handleCpuSliderChange(Number(e.target.value))}
              className={`w-full accent-[var(--aether-accent)] h-1.5 cursor-pointer transition-opacity ${
                limiter.cpuLimitEnabled ? 'opacity-100' : 'opacity-50'
              }`}
            />
          </div>

          {/* RAM Cap */}
          <div className="space-y-1.5">
            <div className="flex items-center justify-between text-[11.5px]">
              <Checkbox
                checked={limiter.ramLimitEnabled}
                onChange={(checked) => {
                  if (ramTimerRef.current !== null) {
                    window.clearTimeout(ramTimerRef.current);
                    ramTimerRef.current = null;
                  }
                  pendingRamRef.current = null;
                  void updateLimiter({ ramLimitEnabled: checked });
                }}
                label={
                  <span className="inline-flex items-center gap-1.5">
                    <MemoryStick className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />
                    <span>{t('limiter.ramLimit')}</span>
                  </span>
                }
              />
              <span
                className={`font-mono tabular-nums text-[11px] font-semibold ${
                  limiter.ramLimitEnabled ? 'text-chrome' : 'text-chrome-muted'
                }`}
              >
                {formatMB(ramDraft)}
              </span>
            </div>
            <input
              type="range"
              min={256}
              max={16384}
              step={256}
              aria-label={t('limiter.ramLimit')}
              value={ramDraft}
              onChange={(e) => handleRamSliderChange(Number(e.target.value))}
              className={`w-full accent-[var(--aether-accent)] h-1.5 cursor-pointer transition-opacity ${
                limiter.ramLimitEnabled ? 'opacity-100' : 'opacity-50'
              }`}
            />
          </div>

          {/* Network Throttle Presets */}
          <div className="space-y-1.5 pt-1 border-t border-chrome">
            <div className="flex items-center gap-1.5 text-[11.5px] font-medium text-chrome-secondary">
              <Wifi className="w-3.5 h-3.5 text-accent" />
              <span>{t('limiter.networkLimit')}</span>
            </div>
            <div className="grid grid-cols-4 gap-1">
              {NET_PRESETS.map((preset) => {
                const isSelected =
                  preset.downKbps === 0
                    ? !limiter.networkLimitEnabled ||
                      (limiter.networkDownloadKbps === 0 && limiter.networkUploadKbps === 0)
                    : limiter.networkLimitEnabled &&
                      limiter.networkDownloadKbps === preset.downKbps &&
                      limiter.networkUploadKbps === preset.upKbps;
                return (
                  <button
                    key={preset.label}
                    type="button"
                    aria-pressed={isSelected}
                    onClick={() =>
                      void updateLimiter({
                        networkLimitEnabled: preset.downKbps > 0,
                        networkDownloadKbps: preset.downKbps,
                        networkUploadKbps: preset.upKbps,
                      })
                    }
                    className={`py-1.5 rounded-lg text-[10.5px] font-semibold border transition-colors tabular-nums ${
                      isSelected
                        ? 'bg-accent text-[var(--aether-accent-fg)] border-accent'
                        : 'bg-chrome-surface border-chrome text-chrome-muted hover:text-chrome hover:border-chrome-strong'
                    }`}
                  >
                    {preset.downKbps === 0 ? t('limiter.unlimited') : preset.label}
                  </button>
                );
              })}
            </div>
          </div>
        </div>
      </div>
    </AnchoredPopover>
  );
};
