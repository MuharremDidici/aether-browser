import React, { useEffect, useState } from 'react';
import { Cpu, Leaf, Moon, Shield, ShieldCheck } from 'lucide-react';
import type { SystemMetrics } from '@shared/types';
import type { ShieldStats } from '@shared/security-types';
import { useI18n } from '../../../i18n';
import { useOverlay, useSettings, useTunnel } from '../../../store/useBrowserStore';
import { formatMB, formatNumber } from '../../../utils/format';

interface NtpTelemetryBarProps {
  shieldStats: ShieldStats;
  metrics: SystemMetrics | null;
  ecoLabel: string;
  showShieldStats?: boolean;
  showEcoStats?: boolean;
  onOpenInternalPage: (page: string) => void;
}

export const NtpTelemetryBar: React.FC<NtpTelemetryBarProps> = React.memo(({
  shieldStats,
  metrics,
  ecoLabel,
  showShieldStats = true,
  showEcoStats = true,
  onOpenInternalPage,
}) => {
  const { api } = useSettings();
  const { tunnelStatus } = useTunnel();
  const { setActivePopover } = useOverlay();
  const { t, lang } = useI18n();
  const [polledMetrics, setPolledMetrics] = useState<SystemMetrics | null>(null);

  useEffect(() => {
    if (!showEcoStats) return;
    let mounted = true;
    const fetchMetrics = () => {
      if (typeof document !== 'undefined' && document.visibilityState === 'hidden') return;
      api.performance
        .getMetrics()
        .then((next) => {
          if (mounted && next) setPolledMetrics(next);
        })
        .catch(() => {});
    };
    fetchMetrics();
    const timer = window.setInterval(fetchMetrics, 5000);
    return () => {
      mounted = false;
      window.clearInterval(timer);
    };
  }, [api, showEcoStats]);

  if (!showShieldStats && !showEcoStats) return null;

  const effectiveMetrics =
    polledMetrics && (!metrics || polledMetrics.timestamp >= metrics.timestamp)
      ? polledMetrics
      : metrics;

  const blockedDisplay = formatNumber(shieldStats.totalBlocked, lang);
  const ramSavedDisplay = effectiveMetrics
    ? formatMB(effectiveMetrics.estimatedMemorySavedMB)
    : '0 MB';
  const cpuDisplay = effectiveMetrics ? `${effectiveMetrics.totalCpuPercent.toFixed(0)}%` : null;
  const ramDisplay = effectiveMetrics ? formatMB(effectiveMetrics.totalMemoryMB) : null;

  const tunnelDotClass =
    tunnelStatus.state === 'connected'
      ? 'bg-emerald-500'
      : tunnelStatus.state === 'connecting'
        ? 'bg-amber-400 animate-pulse'
        : tunnelStatus.state === 'error'
          ? 'bg-rose-500'
          : 'bg-chrome-muted/50';

  const tunnelLabel =
    tunnelStatus.state === 'error'
      ? t('tunnel.errorShort')
      : tunnelStatus.mode === 'tor'
        ? tunnelStatus.state === 'connecting'
          ? t('tunnel.torConnectingShort', {
              percent: Math.round(tunnelStatus.torBootstrapPercent),
            })
          : t('tunnel.torShort')
        : tunnelStatus.mode === 'fast-dpi'
          ? t('tunnel.fastDpiShort')
          : tunnelStatus.mode === 'doh'
            ? t('tunnel.dohShort')
            : t('tunnel.offShort');

  const tunnelToneClass =
    tunnelStatus.state === 'connected'
      ? 'text-[var(--aether-success-fg)]'
      : tunnelStatus.state === 'connecting'
        ? 'text-[var(--aether-warning-fg)]'
        : tunnelStatus.state === 'error'
          ? 'text-[var(--aether-danger-fg)]'
          : 'text-chrome-muted';

  return (
    <div className="surface-specular inline-flex flex-wrap items-center justify-center gap-2.5 px-3.5 h-8 rounded-full bg-chrome-surface/90 border border-chrome text-[11.5px] text-chrome-muted">
      {showShieldStats && (
        <button
          type="button"
          onClick={() => onOpenInternalPage('settings?section=privacy')}
          title={`${t('newtab.adsBlocked')}: ${blockedDisplay}`}
          aria-label={`${t('newtab.adsBlocked')}: ${blockedDisplay}`}
          className="inline-flex items-center gap-1.5 px-1.5 py-0.5 rounded-full hover:bg-chrome-hover hover:text-chrome transition-colors"
        >
          <Shield className="w-3.5 h-3.5 text-[var(--aether-success-fg)] shrink-0" />
          <strong className="text-chrome font-semibold tabular-nums">{blockedDisplay}</strong>
          <span className="hidden sm:inline">{t('shield.adsBlocked')}</span>
        </button>
      )}

      {showShieldStats && showEcoStats && (
        <span aria-hidden="true" className="w-px h-3.5 bg-[var(--aether-border-strong)]" />
      )}

      {showEcoStats && (
        <>
          <button
            type="button"
            onClick={() => onOpenInternalPage('performance')}
            title={`${t('newtab.ramSaved')}: ${ramSavedDisplay}`}
            aria-label={`${t('newtab.ramSaved')}: ${ramSavedDisplay}`}
            className="inline-flex items-center gap-1.5 px-1.5 py-0.5 rounded-full hover:bg-chrome-hover hover:text-chrome transition-colors"
          >
            <Moon className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0" />
            <strong className="text-chrome font-semibold tabular-nums">{ramSavedDisplay}</strong>
            <span className="hidden md:inline">{t('eco.ramSaved')}</span>
          </button>

          {cpuDisplay && ramDisplay && (
            <>
              <span
                aria-hidden="true"
                className="hidden lg:inline-block w-px h-3.5 bg-[var(--aether-border-strong)]"
              />
              <button
                type="button"
                onClick={() => onOpenInternalPage('performance')}
                title={`${t('perf.totalCpu')}: ${cpuDisplay} · ${t('perf.totalRam')}: ${ramDisplay}`}
                className="hidden lg:inline-flex items-center gap-1.5 px-1.5 py-0.5 rounded-full hover:bg-chrome-hover hover:text-chrome transition-colors tabular-nums"
              >
                <Cpu className="w-3.5 h-3.5 text-accent shrink-0" />
                <span className="text-chrome font-medium">{cpuDisplay}</span>
                <span className="opacity-45">·</span>
                <span className="text-chrome font-medium">{ramDisplay}</span>
              </button>
            </>
          )}

          <span aria-hidden="true" className="w-px h-3.5 bg-[var(--aether-border-strong)]" />

          <button
            type="button"
            onClick={() => onOpenInternalPage('performance')}
            title={`${t('newtab.activeEco')}: ${ecoLabel}`}
            aria-label={`${t('newtab.activeEco')}: ${ecoLabel}`}
            className="inline-flex items-center gap-1.5 px-1.5 py-0.5 rounded-full hover:bg-chrome-hover hover:text-chrome transition-colors"
          >
            <Leaf className="w-3.5 h-3.5 text-[var(--aether-success-fg)] shrink-0" />
            <span className="font-medium text-chrome">{ecoLabel}</span>
          </button>
        </>
      )}

      <span aria-hidden="true" className="w-px h-3.5 bg-[var(--aether-border-strong)]" />

      <button
        type="button"
        onClick={() => setActivePopover('tunnel')}
        title={`${t('tunnel.title')}: ${tunnelLabel}`}
        aria-label={`${t('tunnel.title')}: ${tunnelLabel}`}
        className={`inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full hover:bg-chrome-hover transition-colors font-medium ${tunnelToneClass}`}
      >
        <span className={`w-1.5 h-1.5 rounded-full shrink-0 ${tunnelDotClass}`} />
        <ShieldCheck className="w-3.5 h-3.5 shrink-0" />
        <span className="tabular-nums">{tunnelLabel}</span>
      </button>
    </div>
  );
});
NtpTelemetryBar.displayName = 'NtpTelemetryBar';
