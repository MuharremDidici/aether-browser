import React, { useState } from 'react';
import { AlertCircle, ArrowDownToLine, CheckCircle2, RefreshCw, Sparkles, X } from 'lucide-react';
import { useAppUpdate } from '../store/useBrowserStore';
import { useI18n } from '../i18n';

export const UpdateBanner: React.FC = () => {
  const {
    updateState,
    bannerDismissed,
    dismissBanner,
    checkForUpdates,
    downloadUpdate,
    installAndRestart,
  } = useAppUpdate();
  const { t } = useI18n();
  const [busy, setBusy] = useState(false);

  const visible =
    !bannerDismissed &&
    (updateState.status === 'available' ||
      updateState.status === 'downloading' ||
      updateState.status === 'ready' ||
      updateState.status === 'error');

  if (!visible) return null;

  const ver = updateState.latestVersion ?? '';
  const percent = Math.min(100, Math.max(0, Math.round(updateState.percent)));
  const isError = updateState.status === 'error';

  const handleDownload = async () => {
    if (busy) return;
    setBusy(true);
    try {
      await downloadUpdate();
    } finally {
      setBusy(false);
    }
  };

  const handleRestart = async () => {
    if (busy) return;
    setBusy(true);
    try {
      await installAndRestart();
    } finally {
      setBusy(false);
    }
  };

  const handleRetryCheck = async () => {
    if (busy) return;
    setBusy(true);
    try {
      await checkForUpdates();
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      role="status"
      aria-live="polite"
      data-aether-cutout="true"
      data-aether-cutout-persistent="true"
      className={`aether-pop-in surface-popover fixed top-[calc(var(--aether-chrome-top)+8px)] right-4 z-40 w-[340px] max-w-[calc(100vw-32px)] rounded-2xl bg-chrome-surface border p-3.5 space-y-2.5 text-chrome ${
        isError ? 'border-[var(--aether-danger-border)]' : 'border-chrome-strong'
      }`}
    >
      <div className="flex items-start gap-2.5">
        <div
          className={`w-8 h-8 rounded-xl flex items-center justify-center shrink-0 ${
            isError
              ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
              : 'bg-accent-soft text-accent'
          }`}
        >
          {isError ? (
            <AlertCircle className="w-4 h-4" />
          ) : updateState.status === 'ready' ? (
            <CheckCircle2 className="w-4 h-4" />
          ) : (
            <Sparkles className="w-4 h-4" />
          )}
        </div>
        <div className="min-w-0 flex-1">
          <div className="text-[13px] font-semibold truncate">
            {isError
              ? t('updater.statusError')
              : updateState.status === 'ready'
                ? t('updater.readyTitle', { version: ver })
                : updateState.status === 'downloading'
                  ? t('updater.downloadingTitle', { version: ver })
                  : t('updater.availableTitle', { version: ver })}
          </div>
          <div className="text-[11px] text-chrome-muted truncate">
            {isError
              ? updateState.error || t('common.actionFailed')
              : updateState.status === 'ready'
                ? updateState.sha256Verified
                  ? t('updater.shaVerified')
                  : t('updater.readySubtitle')
                : updateState.status === 'downloading'
                  ? `${percent}%`
                  : t('updater.availableSubtitle', { current: updateState.currentVersion })}
          </div>
        </div>
        {updateState.status !== 'downloading' && (
          <button
            type="button"
            aria-label={t('common.close')}
            onClick={dismissBanner}
            className="btn-ghost p-1 shrink-0"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        )}
      </div>

      {updateState.status === 'downloading' && (
        <div
          role="progressbar"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={percent}
          aria-label={t('updater.downloadingTitle', { version: ver })}
          className="w-full h-1.5 rounded-full bg-chrome-bg border border-chrome overflow-hidden"
        >
          <div
            className="h-full bg-accent transition-[width] duration-200"
            style={{ width: `${percent}%` }}
          />
        </div>
      )}

      {updateState.status === 'available' && (
        <div className="flex items-center justify-end gap-2">
          <button
            type="button"
            disabled={busy}
            onClick={dismissBanner}
            className="px-3 py-1.5 rounded-xl bg-chrome-elevated border border-chrome hover:bg-chrome-hover text-[12px] font-medium text-chrome disabled:opacity-45"
          >
            {t('updater.later')}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleDownload()}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-accent hover:opacity-90 text-[var(--aether-accent-fg)] text-[12px] font-semibold disabled:opacity-45 disabled:cursor-not-allowed"
          >
            <ArrowDownToLine className="w-3.5 h-3.5" />
            {t('updater.downloadBtn')}
          </button>
        </div>
      )}

      {updateState.status === 'ready' && (
        <div className="flex items-center justify-end gap-2">
          <button
            type="button"
            disabled={busy}
            onClick={dismissBanner}
            className="px-3 py-1.5 rounded-xl bg-chrome-elevated border border-chrome hover:bg-chrome-hover text-[12px] font-medium text-chrome disabled:opacity-45"
          >
            {t('updater.later')}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleRestart()}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-accent hover:opacity-90 text-[var(--aether-accent-fg)] text-[12px] font-semibold disabled:opacity-45 disabled:cursor-not-allowed"
          >
            <RefreshCw className="w-3.5 h-3.5" />
            {t('updater.restartBtn')}
          </button>
        </div>
      )}

      {isError && (
        <div className="flex items-center justify-end gap-2">
          <button
            type="button"
            disabled={busy}
            onClick={dismissBanner}
            className="px-3 py-1.5 rounded-xl bg-chrome-elevated border border-chrome hover:bg-chrome-hover text-[12px] font-medium text-chrome disabled:opacity-45"
          >
            {t('common.close')}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleRetryCheck()}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-accent hover:opacity-90 text-[var(--aether-accent-fg)] text-[12px] font-semibold disabled:opacity-45 disabled:cursor-not-allowed"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${busy ? 'animate-spin' : ''}`} />
            {t('error.retry')}
          </button>
        </div>
      )}
    </div>
  );
};
