import React from 'react';
import { Leaf, Lock, Moon, Shield } from 'lucide-react';
import type { NtpWidgetConfig, SystemMetrics } from '@shared/types';
import type { ShieldStats } from '@shared/security-types';
import { useI18n } from '../../../i18n';
import { formatBytes, formatMB } from '../../../utils/format';

interface NtpTelemetryCardsProps {
  widgets: NtpWidgetConfig;
  shieldStats: ShieldStats;
  metrics: SystemMetrics | null;
  ecoLabel: string;
  onOpenInternalPage: (page: string) => void;
}

export const NtpTelemetryCards: React.FC<NtpTelemetryCardsProps> = ({
  widgets,
  shieldStats,
  metrics,
  ecoLabel,
  onOpenInternalPage,
}) => {
  const { t } = useI18n();
  if (!widgets.showShieldStats && !widgets.showEcoStats) return null;

  return (
    <div
      className={`max-w-2xl mx-auto grid gap-3 ${
        widgets.showShieldStats && widgets.showEcoStats
          ? 'grid-cols-1 sm:grid-cols-2'
          : 'grid-cols-1 max-w-md'
      }`}
    >
      {widgets.showShieldStats && (
        <button
          type="button"
          onClick={() => onOpenInternalPage('settings?section=privacy')}
          className="surface-specular text-left p-4 rounded-2xl bg-chrome-surface border border-chrome hover:border-accent/60 transition-colors space-y-2"
        >
          <div className="flex items-center justify-between text-[11px] text-chrome-muted">
            <span className="flex items-center gap-1.5 font-medium">
              <Shield className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />
              {t('newtab.adsBlocked')}
            </span>
            <span className="inline-flex items-center gap-1 text-[var(--aether-success-fg)] font-mono">
              <Lock className="w-3 h-3" />
              {shieldStats.httpsUpgrades.toLocaleString()}
            </span>
          </div>
          <div className="text-2xl font-bold tabular-nums">
            {shieldStats.totalBlocked.toLocaleString()}
          </div>
          <div className="flex flex-wrap items-center gap-x-3 gap-y-0.5 text-[11px] text-chrome-muted">
            <span>
              {t('newtab.savedBandwidth', {
                size: formatBytes(shieldStats.estimatedBytesSaved),
              })}
            </span>
            <span>
              {t('newtab.paramsStripped', {
                count: shieldStats.trackingParamsStripped ?? 0,
              })}
            </span>
          </div>
        </button>
      )}

      {widgets.showEcoStats && (
        <button
          type="button"
          onClick={() => onOpenInternalPage('performance')}
          className="surface-specular text-left p-4 rounded-2xl bg-chrome-surface border border-chrome hover:border-accent/60 transition-colors space-y-2"
        >
          <div className="flex items-center justify-between text-[11px] text-chrome-muted">
            <span className="flex items-center gap-1.5 font-medium">
              <Moon className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />
              {t('newtab.ramSaved')}
            </span>
            <span className="inline-flex items-center gap-1 text-[var(--aether-success-fg)] font-medium">
              <Leaf className="w-3 h-3" />
              {ecoLabel}
            </span>
          </div>
          <div className="text-2xl font-bold tabular-nums">
            {metrics ? formatMB(metrics.estimatedMemorySavedMB) : '0 MB'}
          </div>
          <div className="flex items-center justify-between text-[11px] text-chrome-muted">
            <span>
              {t('newtab.sleepingActive', {
                sleeping: metrics?.hibernatedTabCount ?? 0,
                active: metrics?.activeTabCount ?? 1,
              })}
            </span>
            <span>{t('newtab.monitoringActive')}</span>
          </div>
        </button>
      )}
    </div>
  );
};

interface NtpTelemetryBarProps {
  shieldStats: ShieldStats;
  metrics: SystemMetrics | null;
  ecoLabel: string;
  onOpenInternalPage: (page: string) => void;
}

export const NtpTelemetryBar: React.FC<NtpTelemetryBarProps> = ({
  shieldStats,
  metrics,
  ecoLabel,
  onOpenInternalPage,
}) => (
  <div className="surface-specular mx-auto inline-flex items-center gap-3 px-4 py-1.5 rounded-full bg-chrome-surface border border-chrome text-[11px] text-chrome-muted">
    <button
      type="button"
      onClick={() => onOpenInternalPage('settings?section=privacy')}
      className="flex items-center gap-1.5 hover:text-chrome transition-colors"
    >
      <Shield className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />
      <strong className="text-chrome tabular-nums">
        {shieldStats.totalBlocked.toLocaleString()}
      </strong>
    </button>

    <span className="opacity-30">·</span>

    <button
      type="button"
      onClick={() => onOpenInternalPage('performance')}
      className="flex items-center gap-1.5 hover:text-chrome transition-colors"
    >
      <Moon className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />
      <strong className="text-chrome tabular-nums">
        {metrics ? formatMB(metrics.estimatedMemorySavedMB) : '0 MB'}
      </strong>
    </button>

    <span className="opacity-30">·</span>

    <button
      type="button"
      onClick={() => onOpenInternalPage('performance')}
      className="flex items-center gap-1.5 hover:text-chrome transition-colors"
    >
      <Leaf className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />
      <span className="font-medium text-chrome">{ecoLabel}</span>
    </button>
  </div>
);
