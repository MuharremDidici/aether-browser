import React from 'react';
import { ShieldCheck, Unplug } from 'lucide-react';
import type { SyncStatus } from '@shared/security-types';
import { useI18n } from '../../../i18n';

export const SyncStatusBanner: React.FC<{
  status: SyncStatus;
  formattedLastSync: string;
  confirmDisconnect: boolean;
  busyAction: string | null;
  onRequestDisconnect: () => void;
  onCancelDisconnect: () => void;
  onConfirmDisconnect: () => void;
}> = ({
  status,
  formattedLastSync,
  confirmDisconnect,
  busyAction,
  onRequestDisconnect,
  onCancelDisconnect,
  onConfirmDisconnect,
}) => {
  const { t } = useI18n();

  return (
    <>
      <div className="rounded-ae-2xl bg-[var(--aether-tonal-surface-low)] p-4 flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2.5 min-w-0">
          <div
            className={`w-9 h-9 rounded-ae-lg flex items-center justify-center shrink-0 ${
              status.configured
                ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                : 'bg-tonal-tile text-chrome-muted shadow-ae-rest'
            }`}
          >
            <ShieldCheck className="w-4 h-4" />
          </div>
          <div className="min-w-0">
            <div className="flex items-center gap-2 flex-wrap">
              <span className="text-body font-semibold text-chrome">
                {status.syncing
                  ? t('sync.statusSyncing')
                  : status.configured
                    ? t('sync.statusConfigured')
                    : t('sync.statusUnconfigured')}
              </span>
              {status.configured && (
                <span className="text-micro font-mono px-2 py-0.5 rounded-full bg-tonal-tile text-[var(--aether-tonal-teal)] shadow-ae-rest tabular-nums">
                  {t('sync.revisionLabel', { rev: status.revision })}
                </span>
              )}
            </div>
            <p className="text-micro text-chrome-muted truncate">
              {status.namespaceId
                ? `${t('sync.namespaceLabel')}: ${status.namespaceId} · ${formattedLastSync}`
                : formattedLastSync}
            </p>
          </div>
        </div>

        {status.configured && (
          <div>
            {confirmDisconnect ? (
              <div className="flex items-center gap-1.5">
                <span className="text-micro text-chrome-secondary">
                  {t('sync.disconnectConfirm')}
                </span>
                <button
                  type="button"
                  onClick={onConfirmDisconnect}
                  disabled={busyAction !== null}
                  className="px-2.5 py-1 rounded-ae-md bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-micro font-semibold"
                >
                  {t('common.confirm')}
                </button>
                <button
                  type="button"
                  onClick={onCancelDisconnect}
                  className="px-2.5 py-1 rounded-ae-md bg-tonal-tile shadow-ae-rest text-micro text-chrome-secondary"
                >
                  {t('common.cancel')}
                </button>
              </div>
            ) : (
              <button
                type="button"
                onClick={onRequestDisconnect}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-lg bg-tonal-tile hover:bg-[var(--aether-danger-bg)] shadow-ae-rest text-caption text-chrome-secondary hover:text-[var(--aether-danger-fg)] transition-colors"
              >
                <Unplug className="w-3.5 h-3.5" />
                {t('sync.disconnectBtn')}
              </button>
            )}
          </div>
        )}
      </div>

      {status.lastError && (
        <div
          role="alert"
          className="rounded-ae-lg px-3.5 py-2.5 bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-caption border border-[var(--aether-danger-border)]"
        >
          {status.lastError}
        </div>
      )}
    </>
  );
};
