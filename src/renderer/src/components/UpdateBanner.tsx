import React from 'react';
import { ArrowDownToLine, CheckCircle2, RefreshCw, Sparkles, X } from 'lucide-react';
import { useAppUpdate } from '../store/useBrowserStore';
import { useI18n } from '../i18n';

export const UpdateBanner: React.FC = () => {
  const { updateState, bannerDismissed, dismissBanner, downloadUpdate, installAndRestart } =
    useAppUpdate();
  const { t } = useI18n();

  const visible =
    !bannerDismissed &&
    (updateState.status === 'available' ||
      updateState.status === 'downloading' ||
      updateState.status === 'ready');

  if (!visible) return null;

  const ver = updateState.latestVersion ?? '';

  return (
    <div
      role="status"
      aria-live="polite"
      data-aether-cutout="true"
      data-cutout-interactive="true"
      className="surface-popover fixed top-[calc(var(--aether-chrome-top)+8px)] right-4 z-40 w-[340px] max-w-[calc(100vw-32px)] rounded-2xl bg-chrome-surface border border-chrome p-3.5 space-y-2.5 text-chrome"
    >
      <div className="flex items-start gap-2.5">
        <div className="w-8 h-8 rounded-xl bg-accent-soft text-accent flex items-center justify-center shrink-0">
          {updateState.status === 'ready' ? (
            <CheckCircle2 className="w-4 h-4" />
          ) : (
            <Sparkles className="w-4 h-4" />
          )}
        </div>
        <div className="min-w-0 flex-1">
          <div className="text-[13px] font-semibold truncate">
            {updateState.status === 'ready'
              ? t('updater.readyTitle', { version: ver })
              : updateState.status === 'downloading'
                ? t('updater.downloadingTitle', { version: ver })
                : t('updater.availableTitle', { version: ver })}
          </div>
          <div className="text-[11px] text-chrome-muted truncate">
            {updateState.status === 'ready'
              ? updateState.sha256Verified
                ? t('updater.shaVerified')
                : t('updater.readySubtitle')
              : updateState.status === 'downloading'
                ? `${updateState.percent}%`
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
        <div className="w-full h-1.5 rounded-full bg-chrome-bg border border-chrome overflow-hidden">
          <div
            className="h-full bg-accent transition-[width] duration-200"
            style={{ width: `${Math.min(100, Math.max(4, updateState.percent))}%` }}
          />
        </div>
      )}

      {updateState.status === 'available' && (
        <div className="flex items-center justify-end gap-2">
          <button
            type="button"
            onClick={dismissBanner}
            className="px-3 py-1.5 rounded-xl bg-chrome-elevated border border-chrome hover:bg-chrome-hover text-[12px] font-medium text-chrome"
          >
            {t('updater.later')}
          </button>
          <button
            type="button"
            onClick={() => void downloadUpdate()}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-accent hover:opacity-90 text-[var(--aether-accent-fg)] text-[12px] font-semibold"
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
            onClick={dismissBanner}
            className="px-3 py-1.5 rounded-xl bg-chrome-elevated border border-chrome hover:bg-chrome-hover text-[12px] font-medium text-chrome"
          >
            {t('updater.later')}
          </button>
          <button
            type="button"
            onClick={() => void installAndRestart()}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-accent hover:opacity-90 text-[var(--aether-accent-fg)] text-[12px] font-semibold"
          >
            <RefreshCw className="w-3.5 h-3.5" />
            {t('updater.restartBtn')}
          </button>
        </div>
      )}
    </div>
  );
};
