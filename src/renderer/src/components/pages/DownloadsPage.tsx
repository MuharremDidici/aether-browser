import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  Copy,
  Download,
  ExternalLink,
  FolderOpen,
  Link2,
  Pause,
  Play,
  RotateCw,
  Search,
  ShieldAlert,
  ShieldCheck,
  Trash2,
  X,
} from 'lucide-react';
import type { DownloadItem } from '@shared/types';
import { useApi, useDownloads, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { clipboardAutoClear } from '../../utils/clipboard';
import { renderDownloadFileIcon } from '../../utils/downloadIcons';
import { computeItemDownloadProgress } from '../../utils/downloads';
import { formatBytes, formatSpeed, isSafeNavigationUrl } from '../../utils/format';
import { useVirtualList } from '../../hooks/useVirtualList';
import { ModalShell } from '../ModalShell';

type DownloadFilter = 'all' | 'in-progress' | 'completed' | 'failed';

type DownloadVirtualRow =
  | { kind: 'header'; key: string; label: string }
  | { kind: 'item'; key: string; dl: DownloadItem };

interface DownloadRowProps {
  dl: DownloadItem;
  compact: boolean;
  isCopiedSha: boolean;
  isCopiedUrl: boolean;
  isConfirmingDelete: boolean;
  onPause: (id: string) => void;
  onResume: (id: string) => void;
  onCancel: (id: string) => void;
  onRetry: (id: string, url: string) => void;
  onOpen: (dl: DownloadItem) => void;
  onShowInFolder: (id: string) => void;
  onCopyUrl: (id: string, url: string) => void;
  onRequestDelete: (id: string) => void;
  onCancelDelete: () => void;
  onConfirmDelete: (id: string) => void;
  onCopySha: (id: string, sha: string) => void;
}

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

const DownloadRow: React.FC<DownloadRowProps> = React.memo(
  ({
    dl,
    compact,
    isCopiedSha,
    isCopiedUrl,
    isConfirmingDelete,
    onPause,
    onResume,
    onCancel,
    onRetry,
    onOpen,
    onShowInFolder,
    onCopyUrl,
    onRequestDelete,
    onCancelDelete,
    onConfirmDelete,
    onCopySha,
  }) => {
    const { t } = useI18n();
    const { hasKnownTotal, percent: pct } = computeItemDownloadProgress(dl);
    const isFailed = dl.state === 'cancelled' || dl.state === 'interrupted';
    const canCopyUrl = isCopyableDownloadUrl(dl.url);

    return (
      <div
        className={`p-4 rounded-[18px] bg-[var(--aether-tonal-surface-low)] space-y-2.5 transition-colors ${
          dl.isDangerous
            ? 'ring-1 ring-[var(--aether-warning-border)]'
            : isFailed
              ? 'ring-1 ring-[var(--aether-danger-border)]'
              : 'hover:bg-[var(--aether-tonal-surface)]'
        }`}
      >
        <div className="flex items-start justify-between gap-2">
          <div className="min-w-0 flex-1 flex items-start gap-2.5">
            <div className="mt-0.5">{renderDownloadFileIcon(dl.filename, dl.mimeType, 'badge')}</div>
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-2 flex-wrap">
                <span className="text-[13px] font-semibold truncate">{dl.filename}</span>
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
                  <span className="aether-badge bg-accent-soft text-accent shrink-0">
                    {t('downloads.filterInProgress')}
                  </span>
                )}
                {dl.state === 'paused' && (
                  <span className="aether-badge bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] shrink-0">
                    {t('downloads.paused')}
                  </span>
                )}
                {dl.state === 'completed' && !dl.isDangerous && (
                  <span className="aether-badge bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] shrink-0">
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
              <div className="text-[11px] text-chrome-muted truncate">{dl.url}</div>
              {dl.isDangerous && dl.dangerReason && (
                <div className="mt-1 text-[11px] text-[var(--aether-warning-fg)]">
                  {dl.dangerReason}
                </div>
              )}
            </div>
          </div>

          <div className="flex items-center gap-1 shrink-0">
            {dl.state === 'progressing' && (
              <>
                <button
                  type="button"
                  aria-label={t('downloads.pause')}
                  title={t('downloads.pause')}
                  onClick={() => onPause(dl.id)}
                  className="btn-ghost w-7 h-7"
                >
                  <Pause className="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  aria-label={t('common.cancel')}
                  title={t('common.cancel')}
                  onClick={() => onCancel(dl.id)}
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
                  onClick={() => onResume(dl.id)}
                  className="btn-ghost w-7 h-7 text-[var(--aether-success-fg)]"
                >
                  <Play className="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  aria-label={t('common.cancel')}
                  title={t('common.cancel')}
                  onClick={() => onCancel(dl.id)}
                  className="btn-ghost w-7 h-7 hover:bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </>
            )}
            {isFailed && (
              <button
                type="button"
                title={t('downloads.retry')}
                onClick={() => onRetry(dl.id, dl.url)}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 active:scale-95 transition-[opacity,transform] duration-150 text-[11px] font-semibold"
              >
                <RotateCw className="w-3 h-3" />
                {t('downloads.retry')}
              </button>
            )}
            {dl.state === 'completed' && (
              <>
                <button
                  type="button"
                  aria-label={t('downloads.openFile')}
                  title={t('downloads.openFile')}
                  onClick={() => onOpen(dl)}
                  className="inline-flex items-center gap-1 px-2 py-1 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome active:scale-95 transition-[background-color,color,transform] duration-150 text-[11px]"
                >
                  <ExternalLink className="w-3.5 h-3.5" />
                  {!compact && <span>{t('common.open')}</span>}
                </button>
                <button
                  type="button"
                  aria-label={t('downloads.showInFolder')}
                  title={t('downloads.showInFolder')}
                  onClick={() => onShowInFolder(dl.id)}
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
                onClick={() => onCopyUrl(dl.id, dl.url)}
                className={`btn-ghost w-7 h-7 ${
                  isCopiedUrl ? 'text-[var(--aether-success-fg)]' : ''
                }`}
              >
                {isCopiedUrl ? <Check className="w-3.5 h-3.5" /> : <Link2 className="w-3.5 h-3.5" />}
              </button>
            )}
            <button
              type="button"
              aria-label={`${t('common.delete')} ${dl.filename}`}
              title={t('common.delete')}
              onClick={() => onRequestDelete(dl.id)}
              className="btn-ghost w-7 h-7 hover:bg-[var(--aether-danger-bg)] hover:text-[var(--aether-danger-fg)]"
            >
              <Trash2 className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        {isConfirmingDelete && (
          <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[11.5px]">
            <span className="text-[var(--aether-danger-fg)] font-medium">
              {t('downloads.confirmRemove')}
            </span>
            <div className="flex items-center gap-1.5 shrink-0">
              <button
                type="button"
                onClick={() => onConfirmDelete(dl.id)}
                className="px-2.5 py-1 rounded-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[11px] font-semibold hover:opacity-90"
              >
                {t('common.confirm')}
              </button>
              <button
                type="button"
                onClick={onCancelDelete}
                className="px-2.5 py-1 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[11px]"
              >
                {t('common.cancel')}
              </button>
            </div>
          </div>
        )}

        {(dl.state === 'progressing' || dl.state === 'paused') && (
          <div className="space-y-1">
            <div
              role="progressbar"
              aria-label={dl.filename}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={hasKnownTotal ? pct : undefined}
              className="h-1.5 rounded-full bg-[var(--aether-tonal-surface-high)] overflow-hidden"
            >
              {hasKnownTotal ? (
                <div
                  className={`h-full w-full origin-left rounded-full transition-transform duration-150 ease-out ${
                    dl.state === 'paused' ? 'bg-[var(--aether-warning-fg)]' : 'bg-[var(--aether-tonal-teal)]'
                  }`}
                  style={{ transform: `scaleX(${Math.max(0, Math.min(100, pct)) / 100})` }}
                />
              ) : dl.state === 'paused' ? (
                <div className="h-full w-1/3 rounded-full bg-chrome-muted opacity-60" />
              ) : (
                <div className="h-full rounded-full bg-[var(--aether-tonal-teal)] aether-loading-bar" />
              )}
            </div>
            <div className="flex items-center justify-between text-[11px] text-chrome-muted tabular-nums">
              <span>
                {hasKnownTotal
                  ? `${formatBytes(dl.receivedBytes)} / ${formatBytes(dl.totalBytes)} (${pct}%)`
                  : `${formatBytes(dl.receivedBytes)} · ${
                      dl.state === 'paused'
                        ? t('downloads.paused')
                        : t('downloads.indeterminate')
                    }`}
              </span>
              <span className="tabular-nums">
                {dl.state === 'paused'
                  ? t('downloads.paused')
                  : (() => {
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
                    })()}
              </span>
            </div>
          </div>
        )}

        {dl.state === 'completed' && (
          <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-chrome-muted pt-2 border-t border-[var(--aether-border)]">
            <span className="font-mono tabular-nums">{formatBytes(dl.totalBytes || dl.receivedBytes)}</span>
            {dl.sha256 ? (
              <button
                type="button"
                onClick={() => onCopySha(dl.id, dl.sha256!)}
                title={`${t('common.copy')} SHA-256: ${dl.sha256}`}
                className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-[10px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] hover:opacity-90 font-mono text-[11px]"
              >
                <ShieldCheck className="w-3 h-3 shrink-0" />
                <span>SHA-256: {dl.sha256.slice(0, 14)}…</span>
                {isCopiedSha ? <Check className="w-3 h-3" /> : <Copy className="w-2.5 h-2.5 opacity-80" />}
              </button>
            ) : (
              <span className="inline-flex items-center gap-1 text-[11px] text-chrome-muted">
                <ShieldCheck className="w-3 h-3 opacity-60" />
                SHA-256 —
              </span>
            )}
          </div>
        )}
      </div>
    );
  }
);
DownloadRow.displayName = 'DownloadRow';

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

export const DownloadsPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const api = useApi();
  const { downloads, clearUnreadDownload } = useDownloads();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [search, setSearch] = useState('');
  const [filter, setFilter] = useState<DownloadFilter>('all');
  const [confirmClearCompleted, setConfirmClearCompleted] = useState(false);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [confirmDangerousItem, setConfirmDangerousItem] = useState<DownloadItem | null>(null);
  const [copiedShaId, setCopiedShaId] = useState<string | null>(null);
  const [copiedUrlId, setCopiedUrlId] = useState<string | null>(null);
  const shaTimerRef = useRef<number | null>(null);
  const urlTimerRef = useRef<number | null>(null);

  useEffect(() => {
    clearUnreadDownload();
  }, [clearUnreadDownload]);

  useEffect(() => {
    return () => {
      if (shaTimerRef.current !== null) {
        window.clearTimeout(shaTimerRef.current);
      }
      if (urlTimerRef.current !== null) {
        window.clearTimeout(urlTimerRef.current);
      }
    };
  }, []);

  const counts = useMemo(() => {
    let inProgress = 0;
    let completed = 0;
    let failed = 0;
    for (const dl of downloads) {
      if (dl.state === 'progressing' || dl.state === 'paused') inProgress++;
      else if (dl.state === 'completed') completed++;
      else if (dl.state === 'cancelled' || dl.state === 'interrupted') failed++;
    }
    return {
      all: downloads.length,
      'in-progress': inProgress,
      completed,
      failed,
    };
  }, [downloads]);

  const hasClearable = counts.completed > 0 || counts.failed > 0;

  useEffect(() => {
    if (!hasClearable) setConfirmClearCompleted(false);
  }, [hasClearable]);

  const filteredDownloads = useMemo(() => {
    const q = search.trim().toLowerCase();
    return downloads.filter((dl) => {
      if (filter === 'in-progress' && dl.state !== 'progressing' && dl.state !== 'paused') {
        return false;
      }
      if (filter === 'completed' && dl.state !== 'completed') {
        return false;
      }
      if (filter === 'failed' && dl.state !== 'cancelled' && dl.state !== 'interrupted') {
        return false;
      }
      if (!q) return true;
      return dl.filename.toLowerCase().includes(q) || dl.url.toLowerCase().includes(q);
    });
  }, [downloads, filter, search]);

  const groupedDownloads = useMemo(() => {
    const now = new Date();
    const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
    const startOfYesterday = startOfToday - 86_400_000;

    const today = { label: t('history.today'), items: [] as DownloadItem[] };
    const yesterday = { label: t('history.yesterday'), items: [] as DownloadItem[] };
    const older = { label: t('history.older'), items: [] as DownloadItem[] };

    for (const dl of filteredDownloads) {
      const ts = dl.completedAt || dl.startedAt;
      if (ts >= startOfToday) today.items.push(dl);
      else if (ts >= startOfYesterday) yesterday.items.push(dl);
      else older.items.push(dl);
    }

    return [today, yesterday, older].filter((g) => g.items.length > 0);
  }, [filteredDownloads, t]);

  const virtualRows = useMemo<DownloadVirtualRow[]>(() => {
    const rows: DownloadVirtualRow[] = [];
    for (const group of groupedDownloads) {
      rows.push({ kind: 'header', key: `hdr-${group.label}`, label: group.label });
      for (const dl of group.items) {
        rows.push({ kind: 'item', key: dl.id, dl });
      }
    }
    return rows;
  }, [groupedDownloads]);

  const downloadsVirtual = useVirtualList<DownloadVirtualRow>({
    items: virtualRows,
    itemHeight: 74,
    overscan: 5,
  });

  const filterPills: { id: DownloadFilter; label: string; count: number }[] = [
    { id: 'all', label: t('common.all'), count: counts.all },
    { id: 'in-progress', label: t('downloads.filterInProgress'), count: counts['in-progress'] },
    { id: 'completed', label: t('downloads.filterCompleted'), count: counts.completed },
    { id: 'failed', label: t('downloads.failed'), count: counts.failed },
  ];

  const runAction = useCallback(
    (action: () => Promise<unknown>) => {
      action().catch(() => showToast(t('common.actionFailed'), 'error'));
    },
    [showToast, t]
  );

  const handleOpenDownload = useCallback(
    (dl: DownloadItem) => {
      if (dl.isDangerous) {
        setConfirmDangerousItem(dl);
        return;
      }
      runAction(() => api.downloads.open(dl.id));
    },
    [api, runAction]
  );

  const handleDelete = useCallback(
    async (id: string) => {
      try {
        const ok = await api.downloads.delete(id);
        if (ok) {
          showToast(t('downloads.deletedToast'), 'info');
        } else {
          showToast(t('common.actionFailed'), 'error');
        }
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [api, showToast, t]
  );

  const copySha = useCallback(
    async (id: string, sha: string) => {
      try {
        await navigator.clipboard.writeText(sha);
        setCopiedShaId(id);
        if (shaTimerRef.current !== null) window.clearTimeout(shaTimerRef.current);
        shaTimerRef.current = window.setTimeout(() => {
          setCopiedShaId(null);
          shaTimerRef.current = null;
        }, 1600);
        showToast(`SHA-256 · ${t('common.copy')}`, 'success');
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [showToast, t]
  );

  const copyUrl = useCallback(
    async (id: string, url: string) => {
      if (!isCopyableDownloadUrl(url)) return;
      try {
        const ok = await copyDownloadUrlToClipboard(url.trim());
        if (!ok) {
          showToast(t('common.actionFailed'), 'error');
          return;
        }
        setCopiedUrlId(id);
        if (urlTimerRef.current !== null) window.clearTimeout(urlTimerRef.current);
        urlTimerRef.current = window.setTimeout(() => {
          setCopiedUrlId(null);
          urlTimerRef.current = null;
        }, 1600);
        showToast(t('tabs.copiedUrl'), 'success');
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [showToast, t]
  );

  const handleRetry = useCallback(
    async (id: string, url: string) => {
      try {
        const resumed = await api.downloads.resume(id).catch(() => false);
        if (!resumed && url) {
          if (!isSafeNavigationUrl(url)) {
            showToast(t('common.actionFailed'), 'error');
            return;
          }
          await api.tabs.create({ url, activate: false });
        }
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [api, showToast, t]
  );

  const handlePause = useCallback((id: string) => runAction(() => api.downloads.pause(id)), [api, runAction]);
  const handleResume = useCallback((id: string) => runAction(() => api.downloads.resume(id)), [api, runAction]);
  const handleCancel = useCallback((id: string) => runAction(() => api.downloads.cancel(id)), [api, runAction]);
  const handleShowInFolder = useCallback(
    (id: string) => runAction(() => api.downloads.showInFolder(id)),
    [api, runAction]
  );
  const handleRequestDelete = useCallback((id: string) => setConfirmDeleteId(id), []);
  const handleCancelDelete = useCallback(() => setConfirmDeleteId(null), []);
  const handleConfirmDelete = useCallback(
    (id: string) => {
      setConfirmDeleteId(null);
      void handleDelete(id);
    },
    [handleDelete]
  );
  const handleRetryRow = useCallback(
    (id: string, url: string) => {
      void handleRetry(id, url);
    },
    [handleRetry]
  );
  const handleCopyShaRow = useCallback(
    (id: string, sha: string) => {
      void copySha(id, sha);
    },
    [copySha]
  );
  const handleCopyUrlRow = useCallback(
    (id: string, url: string) => {
      void copyUrl(id, url);
    },
    [copyUrl]
  );

  return (
    <div className={`h-full flex flex-col bg-[var(--aether-tonal-surface-lowest)] text-chrome ${compact ? 'p-3' : 'p-6 sm:p-8'}`}>
      <div
        className={`${compact ? 'w-full' : 'max-w-4xl mx-auto w-full'} flex flex-col h-full gap-4 min-h-0`}
      >
        <div className="flex items-center justify-between gap-2.5 flex-wrap shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="w-9 h-9 rounded-[12px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center shrink-0">
              <Download className="w-4 h-4" />
            </div>
            <h1 className="font-display text-[22px] font-bold tracking-[-0.025em] truncate">
              {t('downloads.title')}
            </h1>
            {counts['in-progress'] > 0 && (
              <span className="px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono text-[11px] font-semibold tabular-nums">
                {t('downloads.activeCount', { count: counts['in-progress'] })}
              </span>
            )}
          </div>
          {hasClearable &&
            (confirmClearCompleted ? (
              <div className="flex flex-wrap items-center gap-2 px-3 py-1.5 rounded-[12px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[12px]">
                <span className="text-[var(--aether-danger-fg)] font-medium">
                  {t('downloads.confirmClearCompleted')}
                </span>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => {
                      setConfirmClearCompleted(false);
                      runAction(() => api.downloads.clearCompleted());
                    }}
                    className="px-2.5 py-1 rounded-[10px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[11px] font-semibold"
                  >
                    {t('common.confirm')}
                  </button>
                  <button
                    type="button"
                    onClick={() => setConfirmClearCompleted(false)}
                    className="px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-[11px]"
                  >
                    {t('common.cancel')}
                  </button>
                </div>
              </div>
            ) : (
              <button
                type="button"
                onClick={() => setConfirmClearCompleted(true)}
                className="flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-[12px] font-medium"
              >
                <Trash2 className="w-3.5 h-3.5" />
                {t('downloads.clearCompleted')}
              </button>
            ))}
        </div>

        <div className="space-y-2.5 shrink-0">
          <div className="flex items-center gap-2 h-10 px-3.5 rounded-[12px] bg-[var(--aether-tonal-surface-low)] border border-transparent focus-within:bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] focus-within:border-accent focus-within:shadow-[var(--aether-shadow-rest)]">
            <Search className="w-4 h-4 text-chrome-muted shrink-0" />
            <input
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={t('downloads.searchPlaceholder')}
              aria-label={t('downloads.searchPlaceholder')}
              className="flex-1 min-w-0 bg-transparent text-[13px] outline-none placeholder:text-chrome-muted"
            />
            {search && (
              <button
                type="button"
                aria-label={t('common.clear')}
                title={t('common.clear')}
                onClick={() => setSearch('')}
                className="p-0.5 rounded-full hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            )}
          </div>

          <div className="flex items-center gap-1.5 flex-wrap">
            {filterPills.map((pill) => (
              <button
                key={pill.id}
                type="button"
                aria-pressed={filter === pill.id}
                onClick={() => setFilter(pill.id)}
                className={`h-7 px-3 rounded-full text-[11px] font-medium transition-colors ${
                  filter === pill.id
                    ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold'
                    : 'bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome'
                }`}
              >
                {pill.label} ({pill.count})
              </button>
            ))}
          </div>
        </div>

        <div
          ref={downloadsVirtual.containerRef}
          onScroll={downloadsVirtual.onScroll}
          className="flex-1 overflow-y-auto min-h-0"
        >
          {downloads.length === 0 ? (
            <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] text-center py-14 px-6 text-chrome-muted text-[13px] space-y-2.5">
              <div className="w-11 h-11 mx-auto rounded-[14px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
                <Download className="w-5 h-5" />
              </div>
              <div className="text-[14px] font-semibold text-chrome">{t('downloads.empty')}</div>
              <div className="text-[12px] max-w-sm mx-auto leading-relaxed">
                {t('downloads.emptyDesc')}
              </div>
            </div>
          ) : groupedDownloads.length === 0 ? (
            <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] text-center py-14 px-6 text-chrome-muted text-[13px] space-y-2.5">
              <Search className="w-7 h-7 mx-auto opacity-45" />
              <div>{t('downloads.noMatches')}</div>
            </div>
          ) : (
            <div style={{ height: downloadsVirtual.totalHeight, position: 'relative' }}>
              <div
                style={{ transform: `translateY(${downloadsVirtual.offsetY}px)` }}
                className="space-y-2.5"
              >
                {downloadsVirtual.visibleItems.map(({ item: row }) => {
                  if (row.kind === 'header') {
                    return (
                      <div
                        key={row.key}
                        className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)] px-1 pt-2"
                      >
                        {row.label}
                      </div>
                    );
                  }
                  const dl = row.dl;
                  return (
                    <DownloadRow
                      key={dl.id}
                      dl={dl}
                      compact={compact}
                      isCopiedSha={copiedShaId === dl.id}
                      isCopiedUrl={copiedUrlId === dl.id}
                      isConfirmingDelete={confirmDeleteId === dl.id}
                      onPause={handlePause}
                      onResume={handleResume}
                      onCancel={handleCancel}
                      onRetry={handleRetryRow}
                      onOpen={handleOpenDownload}
                      onShowInFolder={handleShowInFolder}
                      onCopyUrl={handleCopyUrlRow}
                      onRequestDelete={handleRequestDelete}
                      onCancelDelete={handleCancelDelete}
                      onConfirmDelete={handleConfirmDelete}
                      onCopySha={handleCopyShaRow}
                    />
                  );
                })}
              </div>
            </div>
          )}
        </div>
      </div>

      {/* Dangerous File Confirmation Dialog */}
      <ModalShell
        isOpen={confirmDangerousItem !== null}
        onClose={() => setConfirmDangerousItem(null)}
        ariaLabel={t('downloads.execRisk')}
        title={t('downloads.execRisk')}
        icon={<AlertTriangle className="w-4 h-4 text-[var(--aether-warning-fg)]" />}
        closeLabel={t('common.close')}
        maxWidthClassName="max-w-sm"
        scrim
      >
        {confirmDangerousItem && (
          <div className="p-5 space-y-4">
            <p className="text-[12.5px] leading-relaxed text-chrome">
              {t('downloads.confirmDangerous', { name: confirmDangerousItem.filename })}
            </p>
            {confirmDangerousItem.dangerReason && (
              <div className="px-3 py-2 rounded-xl bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[11.5px] text-[var(--aether-warning-fg)]">
                {confirmDangerousItem.dangerReason}
              </div>
            )}
            <div className="flex items-center justify-end gap-2">
              <button
                type="button"
                onClick={() => setConfirmDangerousItem(null)}
                className="px-3 py-1.5 rounded-xl bg-chrome-elevated hover:bg-chrome-hover text-[12px]"
              >
                {t('common.cancel')}
              </button>
              <button
                type="button"
                onClick={() => {
                  const id = confirmDangerousItem.id;
                  setConfirmDangerousItem(null);
                  runAction(() => api.downloads.open(id, true));
                }}
                className="px-3.5 py-1.5 rounded-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[12px] font-semibold hover:opacity-90"
              >
                {t('downloads.openAnyway')}
              </button>
            </div>
          </div>
        )}
      </ModalShell>
    </div>
  );
};
