import React from 'react';
import { AlertTriangle, Check, RefreshCw, Server } from 'lucide-react';
import type { SyncStatus } from '@shared/security-types';
import { useI18n } from '../../../i18n';
import { ToggleSwitch } from '../../ToggleSwitch';
import { SettingCard, SettingRow } from '../SettingsPrimitives';

export const SyncEndpointCard: React.FC<{
  compact: boolean;
  status: SyncStatus;
  hasSavedEndpoint: boolean;
  showUnauthenticatedWarning: boolean;
  endpointUrl: string;
  bearerToken: string;
  endpointError: string | null;
  busyAction: string | null;
  onEndpointUrlChange: (value: string) => void;
  onBearerTokenChange: (value: string) => void;
  onSaveEndpoint: (e: React.FormEvent) => void;
  onRunSyncNow: () => void;
  onToggleAutoSync: (enabled: boolean) => void;
}> = ({
  compact,
  status,
  hasSavedEndpoint,
  showUnauthenticatedWarning,
  endpointUrl,
  bearerToken,
  endpointError,
  busyAction,
  onEndpointUrlChange,
  onBearerTokenChange,
  onSaveEndpoint,
  onRunSyncNow,
  onToggleAutoSync,
}) => {
  const { t } = useI18n();

  return (
    <SettingCard
      title={t('sync.step2Title')}
      description={t('sync.byosCardDesc')}
      badge={
        <span
          className={`inline-flex items-center gap-1 text-[11px] font-mono font-semibold px-2 py-0.5 rounded-full ${
            hasSavedEndpoint
              ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
              : 'bg-[var(--aether-tonal-surface)] text-chrome-secondary'
          }`}
        >
          {hasSavedEndpoint ? <Check className="w-3 h-3" /> : '2'}
        </span>
      }
    >
      <form onSubmit={onSaveEndpoint} noValidate className="space-y-3">
        <div className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}>
          <label className="block space-y-1">
            <span className="text-[11.5px] font-medium text-chrome-secondary">
              {t('sync.endpointLabel')}
            </span>
            <input
              type="url"
              value={endpointUrl}
              onChange={(e) => onEndpointUrlChange(e.target.value)}
              placeholder={t('sync.endpointPlaceholder')}
              aria-label={t('sync.endpointLabel')}
              className="w-full px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            />
          </label>
          <label className="block space-y-1">
            <span className="text-[11.5px] font-medium text-chrome-secondary">
              {t('sync.bearerTokenLabel')}
            </span>
            <input
              type="password"
              value={bearerToken}
              onChange={(e) => onBearerTokenChange(e.target.value)}
              placeholder={
                status.hasBearerToken
                  ? t('sync.bearerTokenSaved')
                  : t('sync.bearerTokenPlaceholder')
              }
              aria-label={t('sync.bearerTokenLabel')}
              className="w-full px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            />
          </label>
        </div>
        {endpointError && (
          <p role="alert" className="text-[11.5px] text-[var(--aether-danger-fg)]">
            {endpointError}
          </p>
        )}
        {showUnauthenticatedWarning && (
          <div
            role="status"
            data-testid="sync-unauthenticated-warning"
            className="flex items-start gap-2 rounded-r-lg px-3 py-2 bg-[var(--aether-warning-bg,rgba(245,158,11,0.12))] text-[var(--aether-warning-fg)] text-[11.5px] border border-[var(--aether-warning-border)]"
          >
            <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
            <span>{t('sync.unauthenticatedWarning')}</span>
          </div>
        )}
        <div className="flex flex-wrap items-center gap-2">
          <button
            type="submit"
            disabled={busyAction !== null}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-r-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium text-chrome transition-colors disabled:opacity-50"
          >
            <Server className="w-3.5 h-3.5" />
            {t('sync.saveEndpointBtn')}
          </button>
          <button
            type="button"
            onClick={onRunSyncNow}
            disabled={
              !status.configured || !status.endpointUrl || status.syncing || busyAction !== null
            }
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-50"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${status.syncing ? 'animate-spin' : ''}`} />
            {t('sync.syncNowBtn')}
          </button>
        </div>
      </form>

      <div className="pt-2.5 border-t border-[var(--aether-border)]">
        <SettingRow label={t('sync.autoSyncLabel')} description={t('sync.autoSyncDesc')}>
          <ToggleSwitch
            checked={Boolean(status.autoSyncEnabled)}
            onChange={onToggleAutoSync}
            disabled={busyAction !== null}
            ariaLabel={t('sync.autoSyncLabel')}
          />
        </SettingRow>
      </div>
    </SettingCard>
  );
};
