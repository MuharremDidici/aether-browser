import React, { useContext, useLayoutEffect, useState } from 'react';
import {
  AlertCircle,
  ArrowDownToLine,
  ArrowUpCircle,
  CheckCircle2,
  ExternalLink,
  RefreshCw,
  X,
} from 'lucide-react';
import {
  ApiContext,
  SettingsContext,
  ToastActionsContext,
} from '../store/contexts';
import { PermissionPromptContext, useAppUpdate } from '../store/useBrowserStore';
import { useI18n } from '../i18n';

const GITHUB_RELEASES_LATEST_URL = 'https://github.com/MuharremDidici/aether-browser/releases/latest';

export const UpdateBanner: React.FC = () => {
  const {
    updateState,
    bannerDismissed,
    dismissBanner,
    checkForUpdates,
    downloadUpdate,
    installAndRestart,
  } = useAppUpdate();
  const permCtx = useContext(PermissionPromptContext);
  const legacySettings = useContext(SettingsContext);
  const apiCtx = useContext(ApiContext);
  const toastCtx = useContext(ToastActionsContext);
  const api = legacySettings?.api ?? apiCtx;
  const hasPermissionBanner = Boolean(permCtx?.currentPrompt);
  const { t } = useI18n();
  const tl = (key: string, fallback: string) => {
    const val = t(key);
    return val === key ? fallback : val;
  };
  const [busy, setBusy] = useState(false);
  const [stackedTopPx, setStackedTopPx] = useState<number | null>(null);

  const hasError = updateState.status === 'error' || Boolean(updateState.error);
  const visible =
    !bannerDismissed &&
    (updateState.status === 'available' ||
      updateState.status === 'downloading' ||
      updateState.status === 'ready' ||
      hasError);

  useLayoutEffect(() => {
    if (!visible || !hasPermissionBanner || typeof window === 'undefined') {
      setStackedTopPx(null);
      return;
    }

    const syncOverlap = () => {
      const permEl = document.querySelector<HTMLElement>('[data-aether-permission-banner="true"]');
      if (!permEl) {
        setStackedTopPx(null);
        return;
      }
      const permRect = permEl.getBoundingClientRect();
      const sidebarOffset =
        Number.parseFloat(
          window.getComputedStyle(document.documentElement).getPropertyValue('--aether-sidebar-offset')
        ) || 0;
      const vw = window.innerWidth || 1280;
      const maxBannerW = Math.max(0, vw - sidebarOffset - 32);
      const bannerW = Math.min(340, maxBannerW);
      const updateLeft = vw - sidebarOffset - 16 - bannerW;
      const nextTop = permRect.right + 12 > updateLeft ? Math.round(permRect.bottom + 8) : null;
      setStackedTopPx((prev) => (prev === nextTop ? prev : nextTop));
    };

    syncOverlap();
    const permEl = document.querySelector<HTMLElement>('[data-aether-permission-banner="true"]');
    const ro =
      typeof ResizeObserver !== 'undefined' && permEl ? new ResizeObserver(syncOverlap) : null;
    if (ro && permEl) ro.observe(permEl);
    const mo =
      typeof MutationObserver !== 'undefined'
        ? new MutationObserver(syncOverlap)
        : null;
    mo?.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ['style'],
    });
    window.addEventListener('resize', syncOverlap);
    window.addEventListener('aether:sync-insets', syncOverlap);
    return () => {
      ro?.disconnect();
      mo?.disconnect();
      window.removeEventListener('resize', syncOverlap);
      window.removeEventListener('aether:sync-insets', syncOverlap);
    };
  }, [visible, hasPermissionBanner]);

  if (!visible) return null;

  const ver = updateState.latestVersion ?? '';
  const percent = Math.min(100, Math.max(0, Math.round(updateState.percent)));
  const isError = hasError;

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

  const handleOpenReleases = () => {
    if (!api?.tabs?.create) return;
    void api.tabs
      .create({ url: GITHUB_RELEASES_LATEST_URL, activate: true })
      .catch(() => toastCtx?.showToast(t('common.actionFailed'), 'error'));
  };

  const announcedPercent = Math.floor(percent / 25) * 25;
  const liveStatusText = isError
    ? t('updater.statusError')
    : updateState.status === 'ready'
      ? t('updater.readyTitle', { version: ver })
      : updateState.status === 'downloading'
        ? `${t('updater.downloadingTitle', { version: ver })} ${announcedPercent}%`
        : t('updater.availableTitle', { version: ver });

  return (
    <div
      role="region"
      aria-label={t('updater.availableTitle', { version: ver })}
      data-aether-cutout="true"
      data-aether-cutout-persistent="true"
      style={stackedTopPx !== null ? { top: `${stackedTopPx}px` } : undefined}
      className={`aether-pop-in surface-popover fixed ${
        stackedTopPx === null ? 'top-[calc(var(--aether-chrome-top)+8px)]' : ''
      } right-[calc(var(--aether-sidebar-offset,0px)+16px)] z-40 w-[340px] max-w-[calc(100vw-var(--aether-sidebar-offset,0px)-32px)] rounded-2xl bg-[var(--aether-tonal-surface-low)] p-4 space-y-2.5 text-chrome ${
        isError ? 'ring-1 ring-[var(--aether-danger-border)]' : ''
      }`}
    >
      <span role="status" aria-live="polite" aria-atomic="true" className="sr-only">
        {liveStatusText}
      </span>
      <div className="flex items-start gap-2.5">
        <div
          className={`w-8 h-8 rounded-xl flex items-center justify-center shrink-0 ${
            isError
              ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
              : 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
          }`}
        >
          {isError ? (
            <AlertCircle className="w-4 h-4" />
          ) : updateState.status === 'ready' ? (
            <CheckCircle2 className="w-4 h-4" />
          ) : (
            <ArrowUpCircle className="w-4 h-4" />
          )}
        </div>
        <div className="min-w-0 flex-1">
          <div className="font-display text-[13px] font-semibold truncate">
            {isError
              ? t('updater.statusError')
              : updateState.status === 'ready'
                ? t('updater.readyTitle', { version: ver })
                : updateState.status === 'downloading'
                  ? t('updater.downloadingTitle', { version: ver })
                  : t('updater.availableTitle', { version: ver })}
          </div>
          <div className={`text-[11px] text-chrome-muted truncate ${updateState.status === 'downloading' ? 'font-mono tabular-nums' : ''}`}>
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
            className="btn-ghost p-1 rounded-lg hover:bg-[var(--aether-tonal-surface-high)] shrink-0"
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
          className="w-full h-1.5 rounded-full bg-[var(--aether-tonal-surface-high)] overflow-hidden"
        >
          <div
            className="h-full w-full origin-left bg-[var(--aether-tonal-indigo)] transition-transform duration-200"
            style={{ transform: `scaleX(${percent / 100})` }}
          />
        </div>
      )}

      {!isError && updateState.status === 'available' && (
        <div className="flex items-center justify-end gap-2">
          <button
            type="button"
            disabled={busy}
            onClick={dismissBanner}
            className="px-3 py-1.5 rounded-xl bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] hover:bg-[var(--aether-tonal-surface-high)] text-[12px] font-medium text-chrome disabled:opacity-45 transition-colors"
          >
            {t('updater.later')}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleDownload()}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-[var(--aether-tonal-indigo)] hover:opacity-95 text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold disabled:opacity-45 disabled:cursor-not-allowed transition-opacity"
          >
            <ArrowDownToLine className="w-3.5 h-3.5" />
            {t('updater.downloadBtn')}
          </button>
        </div>
      )}

      {!isError && updateState.status === 'ready' && (
        <div className="flex items-center justify-end gap-2">
          <button
            type="button"
            disabled={busy}
            onClick={dismissBanner}
            className="px-3 py-1.5 rounded-xl bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] hover:bg-[var(--aether-tonal-surface-high)] text-[12px] font-medium text-chrome disabled:opacity-45 transition-colors"
          >
            {t('updater.later')}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleRestart()}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-[var(--aether-tonal-indigo)] hover:opacity-95 text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold disabled:opacity-45 disabled:cursor-not-allowed transition-opacity"
          >
            <RefreshCw className="w-3.5 h-3.5" />
            {t('updater.restartBtn')}
          </button>
        </div>
      )}

      {isError && (
        <div className="space-y-2">
          <p className="text-[11px] text-chrome-muted leading-snug">
            {tl(
              'updater.errorRecoveryHint',
              'Automatic update failed. Try again or download the latest release directly from GitHub.'
            )}
          </p>
          <div className="flex flex-wrap items-center justify-end gap-2">
            <button
              type="button"
              onClick={handleOpenReleases}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] hover:bg-[var(--aether-tonal-surface-high)] text-[12px] font-medium text-chrome transition-colors"
            >
              <ExternalLink className="w-3.5 h-3.5" />
              {tl('updater.openReleasesFallback', 'Open GitHub Releases')}
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => void handleRetryCheck()}
              className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-[var(--aether-tonal-indigo)] hover:opacity-95 text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold disabled:opacity-45 disabled:cursor-not-allowed transition-opacity"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${busy ? 'animate-spin' : ''}`} />
              {t('error.retry')}
            </button>
          </div>
        </div>
      )}
    </div>
  );
};
