import React from 'react';
import { Cpu, Leaf, Moon, Shield, ShieldCheck } from 'lucide-react';
import { useI18n } from '../../../i18n';
import {
  useMetrics,
  useOverlayCore,
  useShieldStats,
  useTunnel,
} from '../../../store/useBrowserStore';
import { formatMB, formatNumber } from '../../../utils/format';

interface NtpTelemetryBarProps {
  ecoLabel: string;
  showShieldStats?: boolean;
  showEcoStats?: boolean;
  onOpenInternalPage: (page: string) => void;
}

export const NtpTelemetryBar: React.FC<NtpTelemetryBarProps> = React.memo(({
  ecoLabel,
  showShieldStats = true,
  showEcoStats = true,
  onOpenInternalPage,
}) => {
  const { shieldStats } = useShieldStats();
  const { metrics } = useMetrics();
  const { tunnelStatus } = useTunnel();
  const { setActivePopover } = useOverlayCore();
  const { t, lang } = useI18n();

  if (!showShieldStats && !showEcoStats) return null;

  const blockedDisplay = formatNumber(shieldStats.totalBlocked, lang);
  const ramSavedDisplay = metrics ? formatMB(metrics.estimatedMemorySavedMB) : formatMB(0);
  const cpuDisplay = metrics ? `${metrics.totalCpuPercent.toFixed(0)}%` : null;
  const ramDisplay = metrics ? formatMB(metrics.totalMemoryMB) : null;

  const tunnelDotClass =
    tunnelStatus.state === 'connected'
      ? 'bg-[var(--aether-tonal-teal)]'
      : tunnelStatus.state === 'connecting'
        ? 'bg-[var(--aether-warning-fg)] animate-pulse motion-reduce:animate-none'
        : tunnelStatus.state === 'error'
          ? 'bg-[var(--aether-danger-fg)]'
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
            : tunnelStatus.mode === 'proxy'
              ? t('tunnel.proxyShort')
              : t('tunnel.offShort');

  const tunnelToneClass =
    tunnelStatus.state === 'connected'
      ? 'text-[var(--aether-tonal-teal)]'
      : tunnelStatus.state === 'connecting'
        ? 'text-[var(--aether-warning-fg)]'
        : tunnelStatus.state === 'error'
          ? 'text-[var(--aether-danger-fg)]'
          : 'text-chrome-muted';

  return (
    <div className="inline-flex flex-wrap items-center gap-x-2.5 gap-y-1 text-micro text-chrome-muted">
      {showShieldStats && (
        <button
          type="button"
          onClick={() => onOpenInternalPage('settings?section=privacy')}
          title={`${t('newtab.adsBlocked')}: ${blockedDisplay}`}
          aria-label={`${t('newtab.adsBlocked')}: ${blockedDisplay}`}
          className="inline-flex items-center gap-1 hover:text-chrome transition-colors"
        >
          <Shield className="w-3 h-3 text-[var(--aether-tonal-teal)] shrink-0" />
          <strong className="font-mono text-[var(--aether-tonal-teal)] font-semibold tabular-nums">{blockedDisplay}</strong>
          <span className="hidden sm:inline">{t('shield.adsBlocked')}</span>
        </button>
      )}

      {showShieldStats && showEcoStats && (
        <span aria-hidden="true" className="opacity-45">
          ·
        </span>
      )}

      {showEcoStats && (
        <>
          <button
            type="button"
            onClick={() => onOpenInternalPage('performance')}
            title={`${t('newtab.ramSaved')}: ${ramSavedDisplay}`}
            aria-label={`${t('newtab.ramSaved')}: ${ramSavedDisplay}`}
            className="inline-flex items-center gap-1 hover:text-chrome transition-colors"
          >
            <Moon className="w-3 h-3 text-[var(--aether-tonal-indigo)] shrink-0" />
            <strong className="font-mono text-[var(--aether-tonal-indigo)] font-semibold tabular-nums">{ramSavedDisplay}</strong>
            <span className="hidden md:inline">{t('eco.ramSaved')}</span>
          </button>

          {cpuDisplay && ramDisplay && (
            <>
              <span aria-hidden="true" className="hidden lg:inline opacity-45">
                ·
              </span>
              <button
                type="button"
                onClick={() => onOpenInternalPage('performance')}
                title={`${t('perf.totalCpu')}: ${cpuDisplay} · ${t('perf.totalRam')}: ${ramDisplay}`}
                className="hidden lg:inline-flex items-center gap-1 hover:text-chrome transition-colors font-mono tabular-nums"
              >
                <Cpu className="w-3 h-3 text-[var(--aether-tonal-teal)] shrink-0" />
                <span>{cpuDisplay}</span>
                <span className="opacity-45">·</span>
                <span>{ramDisplay}</span>
              </button>
            </>
          )}

          <span aria-hidden="true" className="opacity-45">
            ·
          </span>

          <button
            type="button"
            onClick={() => onOpenInternalPage('performance')}
            title={`${t('newtab.activeEco')}: ${ecoLabel}`}
            aria-label={`${t('newtab.activeEco')}: ${ecoLabel}`}
            className="inline-flex items-center gap-1 hover:text-chrome transition-colors"
          >
            <Leaf className="w-3 h-3 text-[var(--aether-tonal-teal)] shrink-0" />
            <span>{ecoLabel}</span>
          </button>
        </>
      )}

      <span aria-hidden="true" className="opacity-45">
        ·
      </span>

      <button
        type="button"
        onClick={() => setActivePopover('tunnel')}
        title={`${t('tunnel.title')}: ${tunnelLabel}`}
        aria-label={`${t('tunnel.title')}: ${tunnelLabel}`}
        className={`inline-flex items-center gap-1 hover:text-chrome transition-colors ${tunnelToneClass}`}
      >
        <span className={`w-1.5 h-1.5 rounded-full shrink-0 ${tunnelDotClass}`} />
        <ShieldCheck className="w-3 h-3 shrink-0" />
        <span className="font-mono tabular-nums">{tunnelLabel}</span>
      </button>
    </div>
  );
});
NtpTelemetryBar.displayName = 'NtpTelemetryBar';
