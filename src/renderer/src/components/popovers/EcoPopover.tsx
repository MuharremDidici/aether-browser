import React, { useEffect, useRef, useState } from 'react';
import {
  Activity,
  Cpu,
  Eraser,
  Gauge,
  Leaf,
  MemoryStick,
  Moon,
  Wifi,
  Zap,
} from 'lucide-react';
import type { EcoMode, ResourceLimiterConfig } from '@shared/types';
import {
  useApi,
  useMetrics,
  usePopoverState,
  useSettingsCore,
  useTabsActions,
  useToast,
} from '../../store/useBrowserStore';
import { useLatestRef } from '../../hooks/useLatestRef';
import { useI18n } from '../../i18n';
import { formatMB } from '../../utils/format';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { AnchoredPopover } from '../AnchoredPopover';
import { ToggleSwitch } from '../ToggleSwitch';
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
    icon: <Gauge className="w-4 h-4 text-[var(--aether-tonal-indigo)]" />,
    accent: 'bg-tonal-tile ring-1 ring-[color-mix(in_srgb,var(--aether-tonal-indigo)_55%,transparent)]',
  },
  {
    mode: 'balanced',
    icon: <Activity className="w-4 h-4 text-[var(--aether-tonal-indigo)]" />,
    accent: 'bg-tonal-tile ring-1 ring-[color-mix(in_srgb,var(--aether-tonal-indigo)_55%,transparent)]',
  },
  {
    mode: 'eco',
    icon: <Leaf className="w-4 h-4 text-[var(--aether-tonal-teal)]" />,
    accent:
      'bg-[color-mix(in_srgb,var(--aether-tonal-teal-soft)_35%,transparent)] ring-1 ring-[color-mix(in_srgb,var(--aether-tonal-teal)_55%,transparent)]',
  },
  {
    mode: 'ultra-eco',
    icon: <Zap className="w-4 h-4 text-[var(--aether-warning-fg)]" />,
    accent: 'bg-[var(--aether-warning-bg)] ring-1 ring-[var(--aether-warning-border)]',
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
  const { activePopover, setActivePopover } = usePopoverState();
  const { openInternalPage } = useTabsActions();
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
  const apiRef = useLatestRef(api);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const isOpen = activePopover === 'eco';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    popoverTriggerSelector('eco'),
    ariaLabelButtonSelector(t('eco.title')),
    ariaLabelButtonSelector(t('controlCenter.title')),
    ariaLabelButtonSelector(t('toolbar.moreTools')),
  ]);

  useEffect(() => {
    if (pendingCpuRef.current !== null) return;
    setCpuDraft(limiter.cpuLimitPercent);
  }, [limiter.cpuLimitPercent]);

  useEffect(() => {
    if (pendingRamRef.current !== null) return;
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
        void apiRef.current.performance.updateLimiter(patch).catch((err) => {
          logIgnoredError('EcoPopover.flushLimiter', err);
        });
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
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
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
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleTrimMemory = async () => {
    setTrimming(true);
    try {
      const res = await api.performance.trimMemory();
      if (!mountedRef.current) return;
      const mb = Math.max(0, Math.round(res?.freedMB ?? 0));
      showToast(t('limiter.memoryTrimmed', { mb }), 'success');
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      if (mountedRef.current) setTrimming(false);
    }
  };

  const handleHibernateInactive = async () => {
    try {
      const count = await api.tabs.hibernateInactive();
      if (!mountedRef.current) return;
      showToast(`${count} ${t('tabs.hibernated')}`, count > 0 ? 'success' : 'info');
      setActivePopover('none');
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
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
      size="md"
      closeLabel={t('common.close')}
      icon={
        <div className="w-7 h-7 rounded-ae-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
          <Cpu className="w-3.5 h-3.5" />
        </div>
      }
      title={t('eco.title')}
      headerExtra={
        <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono tabular-nums me-1">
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
              className="aether-btn-secondary py-1.5 px-2.5 text-micro rounded-ae-md"
            >
              <Eraser className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
              <span className="truncate">{t('limiter.trimMemory')}</span>
            </button>
            <button
              type="button"
              onClick={() => void handleHibernateInactive()}
              className="inline-flex items-center justify-center gap-1.5 py-1.5 px-2.5 rounded-ae-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-micro font-semibold hover:opacity-95"
            >
              <Moon className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{t('tabs.sleepIdle')}</span>
            </button>
          </div>
          <button
            type="button"
            onClick={() => void openInternalPage('performance')}
            className="w-full flex items-center justify-center gap-1.5 py-1 rounded-ae-lg text-micro font-medium text-chrome-muted hover:text-[var(--aether-tonal-indigo)] hover:bg-[var(--aether-tonal-surface)] transition-colors"
          >
            <Activity className="w-3.5 h-3.5" />
            {t('eco.openTaskManager')}
          </button>
        </div>
      }
    >
      <div className="p-3.5 space-y-2.5">
        {/* Live Telemetry Bar */}
        <div className="grid grid-cols-3 gap-1.5 text-center">
          <div className="py-2.5 px-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
            <div className="text-body font-mono font-bold text-chrome tabular-nums">
              {metrics ? formatMB(metrics.totalMemoryMB) : '—'}
            </div>
            <div className="text-caption text-chrome-muted truncate mt-0.5">{t('eco.ramUsed')}</div>
          </div>
          <div className="py-2.5 px-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
            <div className="text-body font-mono font-bold text-[var(--aether-tonal-teal)] tabular-nums">
              {metrics ? formatMB(metrics.estimatedMemorySavedMB) : formatMB(0)}
            </div>
            <div className="text-caption text-chrome-muted truncate mt-0.5">{t('eco.ramSaved')}</div>
          </div>
          <div className="py-2.5 px-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
            <div className="text-body font-mono font-bold text-chrome tabular-nums">
              {metrics?.hibernatedTabCount ?? 0}
            </div>
            <div className="text-caption text-chrome-muted truncate mt-0.5">{t('eco.sleeping')}</div>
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
                className={`flex items-start gap-2 px-2.5 py-2.5 rounded-ae-lg shadow-ae-rest text-start transition-colors ${
                  active
                    ? p.accent
                    : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)]'
                }`}
              >
                <span className="mt-0.5 shrink-0">{p.icon}</span>
                <div className="min-w-0 flex-1">
                  <div className="text-caption font-semibold truncate text-chrome">
                    {ecoLabels[p.mode].label}
                  </div>
                  <div className="text-caption text-chrome-muted line-clamp-2 leading-snug mt-0.5">
                    {ecoLabels[p.mode].desc}
                  </div>
                </div>
              </button>
            );
          })}
        </div>

        {/* Resource Limiter Controls */}
        <div className="p-3 rounded-ae-lg bg-tonal-tile shadow-ae-rest space-y-3">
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
            <div className="flex items-center justify-between gap-2 text-caption">
              <div className="flex items-center gap-2 min-w-0">
                <ToggleSwitch
                  size="sm"
                  ariaLabel={t('limiter.cpuLimit')}
                  checked={limiter.cpuLimitEnabled}
                  onChange={(checked) => {
                    if (cpuTimerRef.current !== null) {
                      window.clearTimeout(cpuTimerRef.current);
                      cpuTimerRef.current = null;
                    }
                    pendingCpuRef.current = null;
                    void updateLimiter({ cpuLimitEnabled: checked });
                  }}
                />
                <span className="inline-flex items-center gap-1.5 truncate text-chrome-secondary">
                  <Cpu className="w-3.5 h-3.5 text-[var(--aether-info-fg)] shrink-0" />
                  <span className="truncate">{t('limiter.cpuLimit')}</span>
                </span>
              </div>
              <span
                className={`font-mono tabular-nums text-micro font-semibold shrink-0 ${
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
            <div className="flex items-center justify-between gap-2 text-caption">
              <div className="flex items-center gap-2 min-w-0">
                <ToggleSwitch
                  size="sm"
                  ariaLabel={t('limiter.ramLimit')}
                  checked={limiter.ramLimitEnabled}
                  onChange={(checked) => {
                    if (ramTimerRef.current !== null) {
                      window.clearTimeout(ramTimerRef.current);
                      ramTimerRef.current = null;
                    }
                    pendingRamRef.current = null;
                    void updateLimiter({ ramLimitEnabled: checked });
                  }}
                />
                <span className="inline-flex items-center gap-1.5 truncate text-chrome-secondary">
                  <MemoryStick className="w-3.5 h-3.5 text-[var(--aether-success-fg)] shrink-0" />
                  <span className="truncate">{t('limiter.ramLimit')}</span>
                </span>
              </div>
              <span
                className={`font-mono tabular-nums text-micro font-semibold shrink-0 ${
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
          <div className="space-y-1.5 pt-2 border-t border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)]">
            <div className="flex items-center gap-1.5 text-caption font-medium text-chrome-secondary">
              <Wifi className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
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
                    className={`py-1.5 rounded-ae-md text-micro font-mono font-semibold transition-colors tabular-nums ${
                      isSelected
                        ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-ae-rest'
                        : 'bg-chrome-surface text-chrome-muted hover:text-chrome shadow-ae-rest'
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
