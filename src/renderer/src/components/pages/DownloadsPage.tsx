import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  Download,
  Search,
  Trash2,
  X,
} from 'lucide-react';
import type { DownloadItem } from '@shared/types';
import { useApi, useDownloads, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { isSafeNavigationUrl } from '../../utils/format';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { useVirtualList } from '../../hooks/useVirtualList';
import { ModalShell } from '../ModalShell';
import { EmptyState } from '../ui/EmptyState';
import { PageHeader } from '../ui/PageHeader';
import { DownloadRow } from './downloads/DownloadRow';
import {
  copyDownloadUrlToClipboard,
  isCopyableDownloadUrl,
  type DownloadFilter,
  type DownloadVirtualRow,
} from './downloads/downloadPageUtils';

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

  const getRowKey = useCallback((row: DownloadVirtualRow) => row.key, []);
  const downloadsVirtual = useVirtualList<DownloadVirtualRow>({
    items: virtualRows,
    itemHeight: 84,
    overscan: 5,
    getItemKey: getRowKey,
  });

  const filterPills: { id: DownloadFilter; label: string; count: number }[] = [
    { id: 'all', label: t('common.all'), count: counts.all },
    { id: 'in-progress', label: t('downloads.filterInProgress'), count: counts['in-progress'] },
    { id: 'completed', label: t('downloads.filterCompleted'), count: counts.completed },
    { id: 'failed', label: t('downloads.failed'), count: counts.failed },
  ];

  const runAction = useCallback(
    (action: () => Promise<unknown>) => {
      action().catch((err) => {
        logIgnoredError('DownloadsPage.runAction', err);
        showToast(t('common.actionFailed'), 'error');
      });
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
        const resumed = await api.downloads.resume(id).catch((err) => {
          logIgnoredError('DownloadsPage.retryResume', err);
          return false;
        });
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
    <div className={`h-full flex flex-col bg-[var(--aether-tonal-surface-lowest)] text-chrome ${compact ? 'p-3' : 'p-4 sm:p-6'}`}>
      <div
        className={`${compact ? 'w-full' : 'max-w-[1160px] mx-auto w-full'} flex flex-col h-full gap-4 min-h-0`}
      >
        <PageHeader
          compact={compact}
          icon={<Download className="w-4 h-4" />}
          title={t('downloads.title')}
          badge={
            counts['in-progress'] > 0 ? (
              <span className="px-2.5 py-0.5 rounded-full bg-tonal-teal-soft text-tonal-on-teal-soft font-mono text-micro font-semibold tabular-nums">
                {t('downloads.activeCount', { count: counts['in-progress'] })}
              </span>
            ) : undefined
          }
          actions={
            hasClearable ? (
              confirmClearCompleted ? (
                <div className="flex flex-wrap items-center gap-2 px-3 py-1.5 rounded-ae-lg bg-status-danger-bg border border-status-danger-border text-caption">
                  <span className="text-status-danger-fg font-medium">
                    {t('downloads.confirmClearCompleted')}
                  </span>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => {
                        setConfirmClearCompleted(false);
                        runAction(() => api.downloads.clearCompleted());
                      }}
                      className="aether-btn-danger px-2.5 py-1 rounded-ae-md text-micro"
                    >
                      {t('common.confirm')}
                    </button>
                    <button
                      type="button"
                      onClick={() => setConfirmClearCompleted(false)}
                      className="aether-btn-secondary px-2.5 py-1 rounded-ae-md text-micro"
                    >
                      {t('common.cancel')}
                    </button>
                  </div>
                </div>
              ) : (
                <button
                  type="button"
                  onClick={() => setConfirmClearCompleted(true)}
                  className="aether-btn-secondary px-3 py-1.5"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  {t('downloads.clearCompleted')}
                </button>
              )
            ) : undefined
          }
        />

        <div className="space-y-2.5 shrink-0">
          <div className="flex items-center gap-2 h-10 px-3.5 rounded-ae-lg bg-tonal-surface-low border border-transparent focus-within:bg-tonal-tile focus-within:border-accent focus-within:shadow-ae-rest">
            <Search className="w-4 h-4 text-chrome-muted shrink-0" />
            <input
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={t('downloads.searchPlaceholder')}
              aria-label={t('downloads.searchPlaceholder')}
              className="flex-1 min-w-0 bg-transparent text-body focus-visible:outline-none placeholder:text-chrome-muted"
            />
            {search && (
              <button
                type="button"
                aria-label={t('common.clear')}
                title={t('common.clear')}
                onClick={() => setSearch('')}
                className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-full hover:bg-tonal-surface text-chrome-muted hover:text-chrome"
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
                className={`h-7 px-3 rounded-full text-micro font-medium transition-colors ${
                  filter === pill.id
                    ? 'bg-tonal-indigo text-tonal-on-indigo font-semibold'
                    : 'bg-tonal-surface-low hover:bg-tonal-surface text-chrome-muted hover:text-chrome'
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
            <div className="rounded-ae-2xl bg-tonal-surface-low">
              <EmptyState
                icon={<Download className="w-5 h-5" />}
                title={t('downloads.empty')}
                description={t('downloads.emptyDesc')}
              />
            </div>
          ) : groupedDownloads.length === 0 ? (
            <div className="rounded-ae-2xl bg-tonal-surface-low">
              <EmptyState
                icon={<Search className="w-5 h-5" />}
                title={t('downloads.noMatches')}
              />
            </div>
          ) : (
            <div style={{ height: downloadsVirtual.totalHeight, position: 'relative' }}>
              <div style={{ transform: `translateY(${downloadsVirtual.offsetY}px)` }}>
                {downloadsVirtual.visibleItems.map(({ item: row, index }) => {
                  if (row.kind === 'header') {
                    return (
                      <div
                        key={row.key}
                        ref={(el) => downloadsVirtual.measureElement?.(index, el)}
                        className="font-mono text-micro font-semibold text-tonal-teal px-1 pt-2 pb-2"
                      >
                        {row.label}
                      </div>
                    );
                  }
                  const dl = row.dl;
                  return (
                    <div
                      key={row.key}
                      ref={(el) => downloadsVirtual.measureElement?.(index, el)}
                      className="pb-2.5"
                    >
                      <DownloadRow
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
                    </div>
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
            <p className="text-caption leading-relaxed text-chrome">
              {t('downloads.confirmDangerous', { name: confirmDangerousItem.filename })}
            </p>
            {confirmDangerousItem.dangerReason && (
              <div className="px-3 py-2 rounded-ae-xl bg-status-warning-bg border border-status-warning-border text-micro text-status-warning-fg">
                {confirmDangerousItem.dangerReason}
              </div>
            )}
            <div className="flex items-center justify-end gap-2">
              <button
                type="button"
                onClick={() => setConfirmDangerousItem(null)}
                className="aether-btn-secondary px-3 py-1.5"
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
                className="aether-btn-danger px-3.5 py-1.5"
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
