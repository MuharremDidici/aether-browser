import React, { useEffect, useMemo, useRef } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Download,
  ExternalLink,
  FolderOpen,
  Pause,
  Play,
  RotateCw,
  ShieldAlert,
  Trash2,
  X,
} from 'lucide-react';
import {
  useDownloads,
  useOverlay,
  useSettings,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { useFocusTrap } from '../../hooks/useFocusTrap';
import { computeItemDownloadProgress } from '../../utils/downloads';
import { formatBytes, formatSpeed } from '../../utils/format';

export const DownloadsPopover: React.FC = () => {
  const { api } = useSettings();
  const { downloads, clearUnreadDownload } = useDownloads();
  const { activePopover, setActivePopover } = useOverlay();
  const { openInternalPage } = useTabsCore();
  const { showToast } = useToast();
  const { t } = useI18n();
  const dialogRef = useRef<HTMLDivElement>(null);

  const isOpen = activePopover === 'downloads';

  useFocusTrap(isOpen, dialogRef, {
    onEscape: () => setActivePopover('none'),
  });

  useEffect(() => {
    if (isOpen) {
      clearUnreadDownload();
    }
  }, [isOpen, clearUnreadDownload]);

  const recentDownloads = useMemo(() => downloads.slice(0, 10), [downloads]);
  const activeCount = useMemo(
    () => downloads.filter((d) => d.state === 'progressing').length,
    [downloads]
  );
  const hasClearable = useMemo(
    () =>
      downloads.some(
        (d) => d.state === 'completed' || d.state === 'cancelled' || d.state === 'interrupted'
      ),
    [downloads]
  );

  if (!isOpen) return null;

  const runAction = (action: () => Promise<unknown>) => {
    action().catch(() => showToast(t('common.actionFailed'), 'error'));
  };

  const handleDelete = async (id: string) => {
    try {
      const ok = await api.downloads.delete(id);
      if (ok) {
        showToast(t('downloads.deletedToast'), 'info');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleRetry = async (id: string, url: string) => {
    try {
      const resumed = await api.downloads.resume(id).catch(() => false);
      if (!resumed && url) {
        await api.tabs.create({ url, activate: false });
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('downloads.title')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover fixed top-[calc(var(--aether-chrome-top)+2px)] right-2 sm:right-12 w-[372px] max-w-[calc(100vw-16px)] max-h-[calc(100vh-100px)] flex flex-col rounded-2xl bg-chrome-surface border border-chrome p-3.5 gap-3"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between gap-2 shrink-0">
          <div className="flex items-center gap-2 min-w-0">
            <Download className="w-4 h-4 text-accent shrink-0" />
            <span className="text-[14px] font-semibold truncate">{t('downloads.title')}</span>
            {activeCount > 0 && (
              <span className="px-1.5 py-0.5 rounded-full bg-accent-soft text-accent text-[10px] font-semibold tabular-nums shrink-0">
                {t('downloads.activeCount', { count: activeCount })}
              </span>
            )}
          </div>
          <div className="flex items-center gap-1 shrink-0">
            {hasClearable && (
              <button
                type="button"
                title={t('downloads.clearCompleted')}
                onClick={() => runAction(() => api.downloads.clearCompleted())}
                className="px-2 py-1 rounded-lg hover:bg-chrome-hover text-[11px] text-chrome-muted hover:text-chrome"
              >
                {t('downloads.clearCompleted')}
              </button>
            )}
            <button
              type="button"
              aria-label={t('common.close')}
              onClick={() => setActivePopover('none')}
              className="btn-ghost w-6 h-6"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        <div className="flex-1 min-h-0 overflow-y-auto space-y-2 pr-0.5">
          {recentDownloads.length === 0 ? (
            <div className="text-center py-8 text-chrome-muted text-[12px] space-y-1.5">
              <Download className="w-7 h-7 mx-auto opacity-40" />
              <div className="font-medium text-chrome">{t('downloads.empty')}</div>
              <div className="text-[11px] opacity-80">{t('downloads.emptyDesc')}</div>
            </div>
          ) : (
            recentDownloads.map((dl) => {
              const { hasKnownTotal, percent } = computeItemDownloadProgress(dl);
              const isFailed = dl.state === 'cancelled' || dl.state === 'interrupted';
              const isActiveOrPaused = dl.state === 'progressing' || dl.state === 'paused';

              return (
                <div
                  key={dl.id}
                  className={`p-2.5 rounded-xl bg-chrome-bg border space-y-1.5 ${
                    dl.isDangerous
                      ? 'border-amber-500/60'
                      : isFailed
                        ? 'border-rose-500/40'
                        : 'border-chrome'
                  }`}
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5">
                        <span className="text-[12px] font-semibold truncate" title={dl.filename}>
                          {dl.filename}
                        </span>
                        {dl.isDangerous && (
                          <span
                            title={dl.dangerReason || t('downloads.execRisk')}
                            className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-[10px] font-semibold shrink-0"
                          >
                            <AlertTriangle className="w-2.5 h-2.5" />
                            {t('downloads.execRisk')}
                          </span>
                        )}
                        {dl.state === 'completed' && !dl.isDangerous && (
                          <CheckCircle2 className="w-3.5 h-3.5 text-[var(--aether-success-fg)] shrink-0" />
                        )}
                        {isFailed && (
                          <span className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[10px] font-semibold shrink-0">
                            <ShieldAlert className="w-2.5 h-2.5" />
                            {t('downloads.failed')}
                          </span>
                        )}
                      </div>
                      <div className="flex items-center justify-between gap-2 text-[10px] text-chrome-muted tabular-nums mt-0.5">
                        {isActiveOrPaused ? (
                          <>
                            <span>
                              {hasKnownTotal
                                ? `${formatBytes(dl.receivedBytes)} / ${formatBytes(dl.totalBytes)} (${percent}%)`
                                : `${formatBytes(dl.receivedBytes)} · ${t('downloads.indeterminate')}`}
                            </span>
                            <span>
                              {dl.state === 'paused'
                                ? t('downloads.paused')
                                : dl.speedBytesPerSec > 0
                                  ? formatSpeed(dl.speedBytesPerSec)
                                  : ''}
                            </span>
                          </>
                        ) : (
                          <span className="truncate">
                            {formatBytes(dl.totalBytes || dl.receivedBytes)}
                          </span>
                        )}
                      </div>
                    </div>

                    <div className="flex items-center gap-0.5 shrink-0">
                      {dl.state === 'progressing' && (
                        <>
                          <button
                            type="button"
                            aria-label={t('downloads.pause')}
                            title={t('downloads.pause')}
                            onClick={() => runAction(() => api.downloads.pause(dl.id))}
                            className="p-1 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                          >
                            <Pause className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            aria-label={t('common.cancel')}
                            title={t('common.cancel')}
                            onClick={() => runAction(() => api.downloads.cancel(dl.id))}
                            className="p-1 rounded-lg hover:bg-rose-500/20 text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                          >
                            <X className="w-3.5 h-3.5" />
                          </button>
                        </>
                      )}
                      {dl.state === 'paused' && (
                        <>
                          <button
                            type="button"
                            aria-label={t('downloads.resume')}
                            title={t('downloads.resume')}
                            onClick={() => runAction(() => api.downloads.resume(dl.id))}
                            className="p-1 rounded-lg hover:bg-chrome-hover text-[var(--aether-success-fg)]"
                          >
                            <Play className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            aria-label={t('common.cancel')}
                            title={t('common.cancel')}
                            onClick={() => runAction(() => api.downloads.cancel(dl.id))}
                            className="p-1 rounded-lg hover:bg-rose-500/20 text-[var(--aether-danger-fg)]"
                          >
                            <X className="w-3.5 h-3.5" />
                          </button>
                        </>
                      )}
                      {isFailed && (
                        <button
                          type="button"
                          aria-label={t('downloads.retry')}
                          title={t('downloads.retry')}
                          onClick={() => void handleRetry(dl.id, dl.url)}
                          className="p-1 rounded-lg hover:bg-chrome-hover text-accent"
                        >
                          <RotateCw className="w-3.5 h-3.5" />
                        </button>
                      )}
                      {dl.state === 'completed' && (
                        <>
                          <button
                            type="button"
                            aria-label={t('downloads.openFile')}
                            title={t('downloads.openFile')}
                            onClick={() => runAction(() => api.downloads.open(dl.id))}
                            className="p-1 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                          >
                            <ExternalLink className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            aria-label={t('downloads.showInFolder')}
                            title={t('downloads.showInFolder')}
                            onClick={() => runAction(() => api.downloads.showInFolder(dl.id))}
                            className="p-1 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                          >
                            <FolderOpen className="w-3.5 h-3.5" />
                          </button>
                        </>
                      )}
                      <button
                        type="button"
                        aria-label={`${t('common.delete')} ${dl.filename}`}
                        title={t('common.delete')}
                        onClick={() => void handleDelete(dl.id)}
                        className="p-1 rounded-lg hover:bg-rose-500/20 text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  </div>

                  {isActiveOrPaused && (
                    <div className="h-1.5 rounded-full bg-chrome-elevated overflow-hidden">
                      {hasKnownTotal ? (
                        <div
                          className={`h-full rounded-full transition-[width] duration-200 ${
                            dl.state === 'paused' ? 'bg-[var(--aether-warning-fg)]' : 'bg-accent'
                          }`}
                          style={{ width: `${percent}%` }}
                        />
                      ) : (
                        <div
                          className={`h-full rounded-full aether-loading-bar ${
                            dl.state === 'paused' ? 'bg-[var(--aether-warning-fg)]' : 'bg-accent'
                          }`}
                        />
                      )}
                    </div>
                  )}
                </div>
              );
            })
          )}
        </div>

        <button
          type="button"
          onClick={() => void openInternalPage('downloads')}
          className="w-full flex items-center justify-center gap-1.5 py-2 rounded-xl bg-chrome-bg border border-chrome hover:border-accent hover:text-accent text-[12px] font-medium transition-colors shrink-0"
        >
          <ExternalLink className="w-3.5 h-3.5" />
          {t('downloads.viewAll')}
        </button>
      </div>
    </div>
  );
};
