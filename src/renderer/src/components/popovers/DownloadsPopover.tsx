import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  Download,
  ExternalLink,
  FolderOpen,
  Link2,
  Pause,
  Play,
  RotateCw,
  ShieldAlert,
  Trash2,
  X,
} from 'lucide-react';
import {
  useApi,
  useDownloads,
  useOverlayCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { clipboardAutoClear } from '../../utils/clipboard';
import { renderDownloadFileIcon } from '../../utils/downloadIcons';
import { computeItemDownloadProgress } from '../../utils/downloads';
import {
  formatBytes,
  formatNumber,
  formatSpeed,
  isSafeNavigationUrl,
} from '../../utils/format';
import { AnchoredPopover } from '../AnchoredPopover';
import {
  ariaLabelButtonSelector,
  popoverTriggerSelector,
  usePopoverAnchorRect,
} from './usePopoverAnchor';

function isCopyableDownloadUrl(rawUrl?: string | null): rawUrl is string {
  if (!rawUrl || !isSafeNavigationUrl(rawUrl)) return false;
  try {
    const parsed = new URL(rawUrl.trim());
    return parsed.protocol === 'http:' || parsed.protocol === 'https:';
  } catch {
    return false;
  }
}

async function copyDownloadUrlToClipboard(url: string): Promise<boolean> {
  if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(url);
      return true;
    } catch {
      // Fall back to native clipboard bridge
    }
  }
  return clipboardAutoClear(url, 0);
}

function formatEtaSeconds(
  remainingBytes: number,
  speedBytesPerSec: number,
  units: { sec: string; min: string; hour: string }
): string | null {
  if (remainingBytes <= 0 || speedBytesPerSec <= 0) return null;
  const secs = Math.ceil(remainingBytes / speedBytesPerSec);
  if (!Number.isFinite(secs) || secs <= 0) return null;
  if (secs < 60) return `${secs}${units.sec}`;
  const mins = Math.floor(secs / 60);
  const remSecs = secs % 60;
  if (mins < 60) {
    return remSecs > 0 ? `${mins}${units.min} ${remSecs}${units.sec}` : `${mins}${units.min}`;
  }
  const hrs = Math.floor(mins / 60);
  const remMins = mins % 60;
  return remMins > 0 ? `${hrs}${units.hour} ${remMins}${units.min}` : `${hrs}${units.hour}`;
}

export const DownloadsPopover: React.FC = () => {
  const api = useApi();
  const { downloads, clearUnreadDownload } = useDownloads();
  const { activePopover, setActivePopover } = useOverlayCore();
  const { openInternalPage } = useTabsCore();
  const { showToast } = useToast();
  const { t, lang } = useI18n();

  const [confirmOpenId, setConfirmOpenId] = useState<string | null>(null);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [confirmClearCompleted, setConfirmClearCompleted] = useState(false);
  const [copiedUrlId, setCopiedUrlId] = useState<string | null>(null);
  const copyTimerRef = useRef<number | null>(null);

  const isOpen = activePopover === 'downloads';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    popoverTriggerSelector('downloads'),
    ariaLabelButtonSelector(t('toolbar.downloads')),
    ariaLabelButtonSelector(t('menu.downloads')),
    ariaLabelButtonSelector(t('toolbar.moreTools')),
    ariaLabelButtonSelector(t('controlCenter.title')),
  ]);

  useEffect(() => {
    if (isOpen) {
      clearUnreadDownload();
      setConfirmOpenId(null);
      setConfirmDeleteId(null);
      setConfirmClearCompleted(false);
      setCopiedUrlId(null);
    }
  }, [isOpen, clearUnreadDownload]);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  const recentDownloads = useMemo(() => downloads.slice(0, 10), [downloads]);
  const overflowCount = Math.max(0, downloads.length - recentDownloads.length);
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
      if (!resumed && url && isSafeNavigationUrl(url)) {
        await api.tabs.create({ url, activate: false });
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleOpenFile = (id: string, isDangerous: boolean) => {
    if (isDangerous) {
      setConfirmOpenId(id);
      return;
    }
    runAction(() => api.downloads.open(id));
  };

  const handleCopyUrl = async (id: string, url: string) => {
    if (!isCopyableDownloadUrl(url)) return;
    try {
      const ok = await copyDownloadUrlToClipboard(url.trim());
      if (!ok) {
        showToast(t('common.actionFailed'), 'error');
        return;
      }
      setCopiedUrlId(id);
      if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
      copyTimerRef.current = window.setTimeout(() => {
        setCopiedUrlId(null);
        copyTimerRef.current = null;
      }, 1600);
      showToast(t('tabs.copiedUrl'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => setActivePopover('none')}
      ariaLabel={t('downloads.title')}
      anchorRect={anchorRect}
      align="end"
      widthClassName="w-[376px] max-w-[calc(100vw-16px)]"
      closeLabel={t('common.close')}
      icon={
        <div className="w-7 h-7 rounded-[10px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
          <Download className="w-3.5 h-3.5" />
        </div>
      }
      title={
        <span className="flex items-center gap-1.5 min-w-0">
          <span className="truncate">{t('downloads.title')}</span>
          {activeCount > 0 && (
            <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono tabular-nums shrink-0">
              {t('downloads.activeCount', { count: activeCount })}
            </span>
          )}
        </span>
      }
      headerExtra={
        hasClearable ? (
          <button
            type="button"
            title={t('downloads.clearCompleted')}
            aria-label={t('downloads.clearCompleted')}
            onClick={() => setConfirmClearCompleted((v) => !v)}
            className="btn-ghost w-7 h-7 hover:text-[var(--aether-danger-fg)]"
          >
            <Trash2 className="w-3.5 h-3.5" />
          </button>
        ) : undefined
      }
      footer={
        <button
          type="button"
          onClick={() => void openInternalPage('downloads')}
          className="aether-btn-secondary w-full py-1.5 text-[12px]"
        >
          <ExternalLink className="w-3.5 h-3.5 text-chrome-muted" />
          <span>
            {overflowCount > 0
              ? `${t('downloads.viewAll')} (+${formatNumber(overflowCount, lang)})`
              : t('downloads.viewAll')}
          </span>
        </button>
      }
    >
      <div className="p-3.5 space-y-2">
        {hasClearable && confirmClearCompleted && (
          <div className="p-2.5 rounded-[12px] bg-[var(--aether-danger-bg)] space-y-2 text-[11px] shadow-[var(--aether-shadow-rest)]">
            <div className="text-[var(--aether-danger-fg)] leading-snug font-medium">
              {t('downloads.confirmClearCompleted')}
            </div>
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => {
                  setConfirmClearCompleted(false);
                  runAction(() => api.downloads.clearCompleted());
                }}
                className="aether-btn-danger py-1 px-2.5 text-[11px]"
              >
                {t('common.confirm')}
              </button>
              <button
                type="button"
                onClick={() => setConfirmClearCompleted(false)}
                className="aether-btn-secondary py-1 px-2.5 text-[11px]"
              >
                {t('common.cancel')}
              </button>
            </div>
          </div>
        )}
        {recentDownloads.length === 0 ? (
          <div className="text-center py-9 px-3 text-chrome-muted text-[12px] space-y-2">
            <div className="w-10 h-10 rounded-2xl bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] flex items-center justify-center mx-auto text-[var(--aether-tonal-teal)]">
              <Download className="w-5 h-5" />
            </div>
            <div className="font-semibold text-chrome">{t('downloads.empty')}</div>
            <div className="text-[11px] text-chrome-muted leading-snug">{t('downloads.emptyDesc')}</div>
          </div>
        ) : (
          recentDownloads.map((dl) => {
            const { hasKnownTotal, percent } = computeItemDownloadProgress(dl);
            const isFailed = dl.state === 'cancelled' || dl.state === 'interrupted';
            const isActiveOrPaused = dl.state === 'progressing' || dl.state === 'paused';
            const isConfirmingDangerous = confirmOpenId === dl.id;
            const canCopyUrl = isCopyableDownloadUrl(dl.url);
            const isCopiedUrl = copiedUrlId === dl.id;

            return (
              <div
                key={dl.id}
                className={`p-2.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] space-y-2 transition-colors duration-150 ${
                  dl.isDangerous
                    ? 'ring-1 ring-[var(--aether-warning-border)]'
                    : isFailed
                      ? 'ring-1 ring-[var(--aether-danger-border)]'
                      : 'hover:bg-[var(--aether-tonal-surface)]/75'
                }`}
              >
                <div className="flex items-start justify-between gap-2.5">
                  <div className="flex items-start gap-2.5 min-w-0 flex-1">
                    <span className="w-8 h-8 rounded-[10px] bg-[var(--aether-tonal-surface)] flex items-center justify-center shrink-0">
                      {renderDownloadFileIcon(dl.filename, dl.mimeType, 'icon')}
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5 min-w-0 flex-wrap">
                        <span className="text-[12px] font-semibold truncate text-chrome" title={dl.filename}>
                          {dl.filename}
                        </span>
                        {dl.isDangerous && (
                          <span
                            title={dl.dangerReason || t('downloads.execRisk')}
                            className="aether-badge bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] shrink-0"
                          >
                            <AlertTriangle className="w-3 h-3" />
                            {t('downloads.execRisk')}
                          </span>
                        )}
                        {dl.state === 'progressing' && (
                          <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shrink-0">
                            {t('downloads.filterInProgress')}
                          </span>
                        )}
                        {dl.state === 'paused' && (
                          <span className="aether-badge bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] shrink-0">
                            {t('downloads.paused')}
                          </span>
                        )}
                        {dl.state === 'completed' && !dl.isDangerous && (
                          <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shrink-0">
                            <CheckCircle2 className="w-3 h-3" />
                            {t('downloads.filterCompleted')}
                          </span>
                        )}
                        {isFailed && (
                          <span className="aether-badge bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] shrink-0">
                            <ShieldAlert className="w-3 h-3" />
                            {t('downloads.failed')}
                          </span>
                        )}
                      </div>
                      <div className="flex items-center justify-between gap-2 text-[11px] font-mono text-chrome-muted tabular-nums mt-0.5">
                        {isActiveOrPaused ? (
                          <>
                            <span className="truncate">
                              {hasKnownTotal
                                ? `${formatBytes(dl.receivedBytes)} / ${formatBytes(dl.totalBytes)} (${percent}%)`
                                : `${formatBytes(dl.receivedBytes)} · ${dl.state === 'paused' ? t('downloads.paused') : t('downloads.indeterminate')}`}
                            </span>
                            <span className="shrink-0 tabular-nums">
                              {dl.state === 'paused'
                                ? t('downloads.paused')
                                : dl.speedBytesPerSec > 0
                                  ? (() => {
                                      const speed = formatSpeed(dl.speedBytesPerSec);
                                      const eta = hasKnownTotal
                                        ? formatEtaSeconds(
                                            Math.max(0, dl.totalBytes - dl.receivedBytes),
                                            dl.speedBytesPerSec,
                                            {
                                              sec: t('common.unitSecShort'),
                                              min: t('common.unitMinShort'),
                                              hour: t('common.unitHourShort'),
                                            }
                                          )
                                        : null;
                                      return eta ? `${speed} · ~${eta}` : speed;
                                    })()
                                  : ''}
                            </span>
                          </>
                        ) : (
                          <span className="truncate tabular-nums">
                            {formatBytes(dl.totalBytes || dl.receivedBytes)}
                          </span>
                        )}
                      </div>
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
                          className="btn-ghost w-7 h-7"
                        >
                          <Pause className="w-3.5 h-3.5" />
                        </button>
                        <button
                          type="button"
                          aria-label={t('common.cancel')}
                          title={t('common.cancel')}
                          onClick={() => runAction(() => api.downloads.cancel(dl.id))}
                          className="btn-ghost w-7 h-7 hover:bg-[var(--aether-danger-bg)] hover:text-[var(--aether-danger-fg)]"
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
                          className="btn-ghost w-7 h-7 text-[var(--aether-success-fg)]"
                        >
                          <Play className="w-3.5 h-3.5" />
                        </button>
                        <button
                          type="button"
                          aria-label={t('common.cancel')}
                          title={t('common.cancel')}
                          onClick={() => runAction(() => api.downloads.cancel(dl.id))}
                          className="btn-ghost w-7 h-7 hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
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
                        className="btn-ghost w-7 h-7 text-accent"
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
                          onClick={() => handleOpenFile(dl.id, dl.isDangerous)}
                          className="btn-ghost w-7 h-7"
                        >
                          <ExternalLink className="w-3.5 h-3.5" />
                        </button>
                        <button
                          type="button"
                          aria-label={t('downloads.showInFolder')}
                          title={t('downloads.showInFolder')}
                          onClick={() => runAction(() => api.downloads.showInFolder(dl.id))}
                          className="btn-ghost w-7 h-7"
                        >
                          <FolderOpen className="w-3.5 h-3.5" />
                        </button>
                      </>
                    )}
                    {canCopyUrl && (
                      <button
                        type="button"
                        aria-label={t('downloads.copyUrl')}
                        title={t('downloads.copyUrl')}
                        onClick={() => void handleCopyUrl(dl.id, dl.url)}
                        className={`btn-ghost w-7 h-7 ${
                          isCopiedUrl ? 'text-[var(--aether-success-fg)]' : ''
                        }`}
                      >
                        {isCopiedUrl ? (
                          <Check className="w-3.5 h-3.5" />
                        ) : (
                          <Link2 className="w-3.5 h-3.5" />
                        )}
                      </button>
                    )}
                    <button
                      type="button"
                      aria-label={`${t('common.delete')} ${dl.filename}`}
                      title={t('common.delete')}
                      onClick={() => setConfirmDeleteId(dl.id)}
                      className="btn-ghost w-7 h-7 hover:bg-[var(--aether-danger-bg)] hover:text-[var(--aether-danger-fg)]"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>

                {confirmDeleteId === dl.id && (
                  <div className="p-2.5 rounded-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] space-y-2 text-[11px]">
                    <div className="text-[var(--aether-danger-fg)] leading-snug font-medium">
                      {t('downloads.confirmRemove')}
                    </div>
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        onClick={() => {
                          setConfirmDeleteId(null);
                          void handleDelete(dl.id);
                        }}
                        className="aether-btn-danger py-1 px-2.5 text-[11px]"
                      >
                        {t('common.confirm')}
                      </button>
                      <button
                        type="button"
                        onClick={() => setConfirmDeleteId(null)}
                        className="aether-btn-secondary py-1 px-2.5 text-[11px]"
                      >
                        {t('common.cancel')}
                      </button>
                    </div>
                  </div>
                )}

                {isConfirmingDangerous && (
                  <div className="p-2.5 rounded-lg bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] space-y-2 text-[11px]">
                    <div className="text-[var(--aether-warning-fg)] leading-snug font-medium">
                      {t('downloads.confirmDangerous', { name: dl.filename })}
                    </div>
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        onClick={() => {
                          setConfirmOpenId(null);
                          runAction(() => api.downloads.open(dl.id, true));
                        }}
                        className="aether-btn-danger py-1 px-2.5 text-[11px]"
                      >
                        {t('downloads.openAnyway')}
                      </button>
                      <button
                        type="button"
                        onClick={() => setConfirmOpenId(null)}
                        className="aether-btn-secondary py-1 px-2.5 text-[11px]"
                      >
                        {t('common.cancel')}
                      </button>
                    </div>
                  </div>
                )}

                {isActiveOrPaused && (
                  <div
                    role="progressbar"
                    aria-label={dl.filename}
                    aria-valuemin={0}
                    aria-valuemax={100}
                    aria-valuenow={hasKnownTotal ? percent : undefined}
                    className="h-1.5 rounded-full bg-[var(--aether-tonal-surface-high)] overflow-hidden"
                  >
                    {hasKnownTotal ? (
                      <div
                        className={`h-full w-full origin-left rounded-full transition-transform duration-150 ease-out ${
                          dl.state === 'paused' ? 'bg-[var(--aether-warning-fg)]' : 'bg-[var(--aether-tonal-indigo)]'
                        }`}
                        style={{ transform: `scaleX(${Math.max(0, Math.min(100, percent)) / 100})` }}
                      />
                    ) : dl.state === 'progressing' ? (
                      <div className="h-full rounded-full aether-loading-bar bg-[var(--aether-tonal-indigo)]" />
                    ) : (
                      <div className="h-full w-1/3 rounded-full bg-[var(--aether-warning-fg)] opacity-75" />
                    )}
                  </div>
                )}
              </div>
            );
          })
        )}
      </div>
    </AnchoredPopover>
  );
};
