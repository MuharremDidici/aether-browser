import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Clock, RotateCcw, Trash2 } from 'lucide-react';
import type { HistoryEntry } from '@shared/types';
import {
  useActiveTab,
  useApi,
  useOverlayActions,
  useToast,
  useWorkspaceSummary,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { useLatestRef } from '../../hooks/useLatestRef';
import { isInternalUrl } from '../../utils/format';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { openUrlInBrowser } from '../../utils/navigation';
import { useVirtualList } from '../../hooks/useVirtualList';
import { getLocalizedWorkspaceName } from '../TabItem';
import { EmptyState } from '../ui/EmptyState';
import { PageHeader } from '../ui/PageHeader';
import { HistoryEntryRow } from './history/HistoryEntryRow';
import { HistoryFiltersBar } from './history/HistoryFiltersBar';

const HISTORY_PAGE_SIZE = 50;
const UNDO_HISTORY_TIMEOUT_MS = 5000;

interface PendingHistoryDelete {
  entry: HistoryEntry;
  index: number;
}

type HistoryVirtualRow =
  | { kind: 'header'; key: string; label: string; count: number }
  | { kind: 'entry'; key: string; entry: HistoryEntry };

export const HistoryPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const api = useApi();
  const { activeTab, activeTabId } = useActiveTab();
  const { workspaces, activeWorkspaceId, activeWorkspace } = useWorkspaceSummary();
  const { setClearDataModalOpen } = useOverlayActions();
  const { showToast } = useToast();
  const { t, lang } = useI18n();

  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState(false);
  const [hasMore, setHasMore] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [search, setSearch] = useState('');
  const [selectedScope, setSelectedScope] = useState<string>(activeWorkspaceId);
  const [confirmClearWs, setConfirmClearWs] = useState(false);
  const [confirmDeleteSelected, setConfirmDeleteSelected] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [confirmDomainKey, setConfirmDomainKey] = useState<string | null>(null);
  const [failedFavicons, setFailedFavicons] = useState<Record<string, boolean>>({});
  const [pendingDeleteUndo, setPendingDeleteUndo] = useState<PendingHistoryDelete | null>(null);
  const pendingDeleteUndoRef = useRef<PendingHistoryDelete | null>(null);
  const undoTimerRef = useRef<number | null>(null);
  const entriesRef = useLatestRef(entries);
  const apiRef = useLatestRef(api);
  const mountedRef = useRef(true);
  const querySeqRef = useRef(0);
  const loadedLimitRef = useRef(HISTORY_PAGE_SIZE);
  const activeTabIdRef = useLatestRef(activeTabId);

  const commitPendingDelete = useCallback(
    (entryId: string) => {
      void apiRef.current.history.delete(entryId).catch(() => {
        if (mountedRef.current) {
          showToast(t('common.actionFailed'), 'error');
        }
      });
    },
    [apiRef, showToast, t]
  );

  const flushPendingDelete = useCallback(() => {
    if (undoTimerRef.current !== null) {
      window.clearTimeout(undoTimerRef.current);
      undoTimerRef.current = null;
    }
    const pending = pendingDeleteUndoRef.current;
    if (!pending) return;
    pendingDeleteUndoRef.current = null;
    if (mountedRef.current) {
      setPendingDeleteUndo(null);
    }
    commitPendingDelete(pending.entry.id);
  }, [commitPendingDelete]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (undoTimerRef.current !== null) {
        window.clearTimeout(undoTimerRef.current);
        undoTimerRef.current = null;
      }
      const pending = pendingDeleteUndoRef.current;
      if (pending) {
        pendingDeleteUndoRef.current = null;
        void apiRef.current.history
          .delete(pending.entry.id)
          .catch((err) => logIgnoredError('HistoryPage.flushDeleteOnUnmount', err));
      }
    };
  }, [apiRef]);
  const prevTabLoadingRef = useRef<{ id: string | null; isLoading: boolean; url: string }>({
    id: activeTab?.id ?? null,
    isLoading: Boolean(activeTab?.isLoading),
    url: activeTab?.url ?? '',
  });

  const isLockedToActive = Boolean(activeWorkspace?.strictIsolation || activeWorkspace?.isPrivate);

  useEffect(() => {
    setSelectedScope(activeWorkspaceId);
    setConfirmClearWs(false);
  }, [activeWorkspaceId, activeWorkspace?.strictIsolation]);

  const workspaceMap = useMemo(() => {
    const map = new Map<string, (typeof workspaces)[number]>();
    for (const ws of workspaces) {
      map.set(ws.id, ws);
    }
    return map;
  }, [workspaces]);

  const visibleFilterWorkspaces = useMemo(
    () =>
      workspaces.filter(
        (ws) => !ws.isPrivate && (!ws.strictIsolation || ws.id === activeWorkspaceId)
      ),
    [workspaces, activeWorkspaceId]
  );

  const effectiveScope = isLockedToActive ? activeWorkspaceId : selectedScope;

  const load = useCallback(
    async (preserveLimit = false) => {
      const seq = ++querySeqRef.current;
      const targetLimit = preserveLimit
        ? Math.max(HISTORY_PAGE_SIZE, loadedLimitRef.current)
        : HISTORY_PAGE_SIZE;
      loadedLimitRef.current = targetLimit;
      setLoadingMore(false);
      setLoadError(false);
      try {
        const wsParam = effectiveScope === 'all' ? null : effectiveScope;
        const list = await api.history.query(
          search.trim() || undefined,
          targetLimit + 1,
          wsParam
        );
        if (querySeqRef.current !== seq) return;
        setHasMore(list.length > targetLimit);
        const pendingId = pendingDeleteUndoRef.current?.entry.id;
        const trimmed = list
          .slice(0, targetLimit)
          .filter((item) => item.id !== pendingId);
        setEntries(trimmed);
        const validIds = new Set(trimmed.map((item) => item.id));
        setSelectedIds((prev) => {
          if (prev.size === 0) return prev;
          const next = new Set<string>();
          for (const id of prev) {
            if (validIds.has(id)) next.add(id);
          }
          return next.size === prev.size ? prev : next;
        });
      } catch {
        if (querySeqRef.current === seq) {
          setEntries([]);
          setHasMore(false);
          setLoadError(true);
        }
      } finally {
        if (querySeqRef.current === seq) {
          setLoading(false);
        }
      }
    },
    [api, search, effectiveScope]
  );

  const handleLoadMore = useCallback(async () => {
    if (loadingMore || !hasMore) return;
    const seq = querySeqRef.current;
    const nextLimit = loadedLimitRef.current + HISTORY_PAGE_SIZE;
    setLoadingMore(true);
    try {
      const wsParam = effectiveScope === 'all' ? null : effectiveScope;
      const list = await api.history.query(search.trim() || undefined, nextLimit + 1, wsParam);
      if (querySeqRef.current !== seq) return;
      loadedLimitRef.current = nextLimit;
      setHasMore(list.length > nextLimit);
      const pendingId = pendingDeleteUndoRef.current?.entry.id;
      const trimmed = list
        .slice(0, nextLimit)
        .filter((item) => item.id !== pendingId);
      setEntries((prev) => {
        const existingById = new Map(prev.map((item) => [item.id, item]));
        const next: HistoryEntry[] = [];
        for (const item of trimmed) {
          const existing = existingById.get(item.id);
          if (
            existing &&
            existing.lastVisitedAt === item.lastVisitedAt &&
            existing.visitCount === item.visitCount &&
            existing.title === item.title
          ) {
            next.push(existing);
          } else {
            next.push(item);
          }
        }
        return next;
      });
    } catch {
      if (querySeqRef.current === seq) {
        showToast(t('common.actionFailed'), 'error');
      }
    } finally {
      if (querySeqRef.current === seq) {
        setLoadingMore(false);
      }
    }
  }, [api, effectiveScope, hasMore, loadingMore, search, showToast, t]);

  useEffect(() => {
    setConfirmDeleteSelected(false);
  }, [search, effectiveScope]);

  useEffect(() => {
    const timer = window.setTimeout(() => void load(false), 100);
    return () => window.clearTimeout(timer);
  }, [load]);

  // Incremental live refresh ONLY when a tab finishes loading a non-internal URL (not on tab switches)
  useEffect(() => {
    const prev = prevTabLoadingRef.current;
    const curId = activeTab?.id ?? null;
    const curLoading = Boolean(activeTab?.isLoading);
    const curUrl = activeTab?.url ?? '';
    prevTabLoadingRef.current = { id: curId, isLoading: curLoading, url: curUrl };

    const finishedLoadingSameTab =
      curId !== null &&
      prev.id === curId &&
      prev.isLoading &&
      !curLoading &&
      Boolean(curUrl) &&
      !isInternalUrl(curUrl);
    if (!finishedLoadingSameTab) return;

    const seq = querySeqRef.current;
    const timer = window.setTimeout(async () => {
      try {
        const wsParam = effectiveScope === 'all' ? null : effectiveScope;
        const recent = await api.history.query(
          search.trim() || undefined,
          HISTORY_PAGE_SIZE,
          wsParam
        );
        if (querySeqRef.current !== seq) return;
        setEntries((current) => {
          const pendingId = pendingDeleteUndoRef.current?.entry.id;
          const filteredRecent = recent.filter((r) => r.id !== pendingId);
          const recentIds = new Set(filteredRecent.map((r) => r.id));
          const tail = current.filter((item) => !recentIds.has(item.id) && item.id !== pendingId);
          return [...filteredRecent, ...tail];
        });
      } catch {
        // ignore background live-refresh failure
      }
    }, 250);
    return () => window.clearTimeout(timer);
  }, [activeTab?.id, activeTab?.url, activeTab?.isLoading, api, effectiveScope, search]);

  // Refresh history strictly when ClearDataModal actually clears history (skip on cancel / non-history clears)
  useEffect(() => {
    const onBrowsingDataCleared = (e: Event) => {
      const detail = (e as CustomEvent<{ history?: boolean }>).detail;
      if (detail && detail.history === false) return;
      void load(false);
    };
    window.addEventListener('aether:browsing-data-cleared', onBrowsingDataCleared);
    return () => {
      window.removeEventListener('aether:browsing-data-cleared', onBrowsingDataCleared);
    };
  }, [load]);

  const grouped = useMemo(() => {
    const now = new Date();
    const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
    const startOfYesterday = startOfToday - 86_400_000;
    const startOfWeek = startOfToday - 7 * 86_400_000;

    const todayGroup = { label: t('history.today'), items: [] as HistoryEntry[] };
    const yesterdayGroup = { label: t('history.yesterday'), items: [] as HistoryEntry[] };
    const weekGroup = { label: t('history.last7Days'), items: [] as HistoryEntry[] };
    const olderGroup = { label: t('history.older'), items: [] as HistoryEntry[] };

    for (const item of entries) {
      if (item.lastVisitedAt >= startOfToday) todayGroup.items.push(item);
      else if (item.lastVisitedAt >= startOfYesterday) yesterdayGroup.items.push(item);
      else if (item.lastVisitedAt >= startOfWeek) weekGroup.items.push(item);
      else olderGroup.items.push(item);
    }
    return [todayGroup, yesterdayGroup, weekGroup, olderGroup].filter((g) => g.items.length > 0);
  }, [entries, t]);

  const virtualRows = useMemo<HistoryVirtualRow[]>(() => {
    const rows: HistoryVirtualRow[] = [];
    for (const g of grouped) {
      rows.push({ kind: 'header', key: `hdr-${g.label}`, label: g.label, count: g.items.length });
      for (const entry of g.items) {
        rows.push({ kind: 'entry', key: entry.id, entry });
      }
    }
    return rows;
  }, [grouped]);

  const getHistoryRowKey = useCallback((row: HistoryVirtualRow) => row.key, []);
  const historyVirtual = useVirtualList<HistoryVirtualRow>({
    items: virtualRows,
    itemHeight: 62,
    overscan: 6,
    getItemKey: getHistoryRowKey,
  });

  const openUrl = useCallback(
    (url: string, background = false) => {
      void openUrlInBrowser(api, url, {
        activeTabId: activeTabIdRef.current,
        background,
        onError: () => showToast(t('common.actionFailed'), 'error'),
      });
    },
    [api, activeTabIdRef, showToast, t]
  );

  const copyUrl = useCallback(
    async (url: string) => {
      try {
        await navigator.clipboard.writeText(url);
        showToast(t('bookmarks.copyUrl'), 'success');
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [showToast, t]
  );

  const selectedWsObj = effectiveScope !== 'all' ? workspaceMap.get(effectiveScope) : undefined;

  const handleClearWorkspace = async () => {
    if (effectiveScope === 'all' || selectedWsObj?.isPrivate) return;
    flushPendingDelete();
    try {
      await api.history.clear('all', effectiveScope);
      setSelectedIds(new Set());
      setConfirmDeleteSelected(false);
      await load(false);
      const wsLabel = selectedWsObj ? getLocalizedWorkspaceName(selectedWsObj, t) : effectiveScope;
      showToast(t('history.clearedWorkspaceToast', { name: wsLabel }), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const allVisibleSelected =
    entries.length > 0 && entries.every((item) => selectedIds.has(item.id));

  const toggleSelectEntry = useCallback((id: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
    setConfirmDeleteSelected(false);
  }, []);

  const handleToggleSelectAll = useCallback(() => {
    setConfirmDeleteSelected(false);
    if (allVisibleSelected || selectedIds.size > 0) {
      setSelectedIds(new Set());
    } else {
      setSelectedIds(new Set(entries.map((item) => item.id)));
    }
  }, [allVisibleSelected, entries, selectedIds.size]);

  const handleDeleteSelected = async () => {
    if (selectedIds.size === 0) return;
    flushPendingDelete();
    const ids = Array.from(selectedIds);
    try {
      const deleted = await api.history.deleteBatch(ids);
      setSelectedIds(new Set());
      setConfirmDeleteSelected(false);
      await load(true);
      showToast(t('history.deletedBatchToast', { count: deleted || ids.length }), 'info');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleDeleteDomain = useCallback(
    async (host: string) => {
      if (!host) return;
      setConfirmDomainKey(null);
      try {
        const deleted = await api.history.deleteDomain(
          host,
          effectiveScope === 'all' ? null : effectiveScope
        );
        await load(true);
        showToast(t('history.deletedDomainToast', { count: deleted, domain: host }), 'info');
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [api, effectiveScope, load, showToast, t]
  );

  const handleFaviconError = useCallback((id: string) => {
    setFailedFavicons((prev) => (prev[id] ? prev : { ...prev, [id]: true }));
  }, []);
  const handleRequestDeleteDomain = useCallback((id: string) => setConfirmDomainKey(id), []);
  const handleCancelDeleteDomain = useCallback(() => setConfirmDomainKey(null), []);
  const handleConfirmDeleteDomain = useCallback(
    (host: string) => {
      void handleDeleteDomain(host);
    },
    [handleDeleteDomain]
  );
  const handleCopyUrlRow = useCallback(
    (url: string) => {
      void copyUrl(url);
    },
    [copyUrl]
  );
  const handleDeleteEntry = useCallback(
    (id: string) => {
      const currentEntries = entriesRef.current;
      const index = currentEntries.findIndex((item) => item.id === id);
      if (index === -1) return;
      const target = currentEntries[index];
      if (!target) return;

      flushPendingDelete();

      const pending: PendingHistoryDelete = { entry: target, index };
      pendingDeleteUndoRef.current = pending;
      setPendingDeleteUndo(pending);
      setEntries((prev) => prev.filter((item) => item.id !== id));
      setSelectedIds((prev) => {
        if (!prev.has(id)) return prev;
        const next = new Set(prev);
        next.delete(id);
        return next;
      });
      setConfirmDomainKey((prev) => (prev === id ? null : prev));

      undoTimerRef.current = window.setTimeout(() => {
        undoTimerRef.current = null;
        const staged = pendingDeleteUndoRef.current;
        if (!staged || staged.entry.id !== id) return;
        pendingDeleteUndoRef.current = null;
        if (mountedRef.current) {
          setPendingDeleteUndo(null);
        }
        commitPendingDelete(id);
      }, UNDO_HISTORY_TIMEOUT_MS);

      showToast(t('history.entryDeletedUndo'), 'info');
    },
    [commitPendingDelete, entriesRef, flushPendingDelete, showToast, t]
  );

  const handleUndoDeleteEntry = useCallback(() => {
    const staged = pendingDeleteUndoRef.current;
    if (!staged) return;
    if (undoTimerRef.current !== null) {
      window.clearTimeout(undoTimerRef.current);
      undoTimerRef.current = null;
    }
    pendingDeleteUndoRef.current = null;
    setPendingDeleteUndo(null);
    setEntries((prev) => {
      if (prev.some((item) => item.id === staged.entry.id)) return prev;
      const next = [...prev];
      const insertAt = Math.max(0, Math.min(staged.index, next.length));
      next.splice(insertAt, 0, staged.entry);
      return next;
    });
  }, []);

  return (
    <div
      className={`h-full flex flex-col bg-tonal-surface-lowest text-chrome ${compact ? 'p-3' : 'p-4 sm:p-6'}`}
    >
      <a
        href="#history-main-content"
        className="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:start-2 focus:z-toast focus:px-3 focus:py-1.5 focus:rounded-ae-lg focus:bg-tonal-indigo focus:text-tonal-on-indigo focus:text-caption focus:font-semibold focus:shadow-ae-raised"
      >
        {t('common.skipToContent')}
      </a>
      <div
        className={`${compact ? 'w-full' : 'max-w-[1160px] mx-auto w-full'} flex flex-col h-full gap-4 min-h-0`}
      >
        <PageHeader
          compact={compact}
          icon={<Clock className="w-4 h-4" />}
          title={t('history.title')}
          badge={
            entries.length > 0 ? (
              <span className="px-2.5 py-0.5 rounded-full bg-tonal-surface-low text-micro font-mono text-tonal-teal tabular-nums">
                {entries.length}
              </span>
            ) : undefined
          }
          actions={
            <>
              {effectiveScope !== 'all' &&
                !selectedWsObj?.isPrivate &&
                (confirmClearWs ? (
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={async () => {
                        setConfirmClearWs(false);
                        await handleClearWorkspace();
                      }}
                      className="aether-btn-danger px-2.5 py-1.5"
                    >
                      {t('common.confirm')}
                    </button>
                    <button
                      type="button"
                      onClick={() => setConfirmClearWs(false)}
                      className="aether-btn-secondary px-2.5 py-1.5"
                    >
                      {t('common.cancel')}
                    </button>
                  </div>
                ) : (
                  <button
                    type="button"
                    onClick={() => setConfirmClearWs(true)}
                    className="aether-btn-secondary px-3 py-1.5"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                    {t('history.clearWorkspace')}
                  </button>
                ))}
              <button
                type="button"
                onClick={() => setClearDataModalOpen(true)}
                className="aether-btn-danger px-3 py-1.5"
              >
                <Trash2 className="w-3.5 h-3.5" />
                {t('history.clearData')}
              </button>
            </>
          }
        />

        <HistoryFiltersBar
          isLockedToActive={isLockedToActive}
          activeWorkspace={activeWorkspace}
          visibleFilterWorkspaces={visibleFilterWorkspaces}
          effectiveScope={effectiveScope}
          search={search}
          entriesCount={entries.length}
          selectedCount={selectedIds.size}
          confirmDeleteSelected={confirmDeleteSelected}
          onSelectScope={setSelectedScope}
          onSearchChange={setSearch}
          onToggleSelectAll={handleToggleSelectAll}
          onRequestDeleteSelected={() => setConfirmDeleteSelected(true)}
          onConfirmDeleteSelected={() => void handleDeleteSelected()}
          onCancelDeleteSelected={() => setConfirmDeleteSelected(false)}
          t={t}
        />

        {pendingDeleteUndo && (
          <div
            role="status"
            aria-live="polite"
            className="flex items-center justify-between gap-3 px-3.5 py-2 rounded-ae-lg bg-tonal-surface-low border border-chrome text-caption shrink-0"
          >
            <span className="truncate text-chrome-secondary">
              {t('history.entryDeletedUndo')}:{' '}
              <strong className="text-chrome font-medium">
                {pendingDeleteUndo.entry.title || pendingDeleteUndo.entry.url}
              </strong>
            </span>
            <button
              type="button"
              onClick={handleUndoDeleteEntry}
              className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-ae-md bg-tonal-indigo text-tonal-on-indigo text-caption font-semibold hover:opacity-95 shrink-0"
            >
              <RotateCcw className="w-3.5 h-3.5" />
              <span>{t('common.undo')}</span>
            </button>
          </div>
        )}

        <div
          id="history-main-content"
          tabIndex={-1}
          ref={historyVirtual.containerRef}
          onScroll={historyVirtual.onScroll}
          className="flex-1 overflow-y-auto min-h-0 focus:outline-none"
        >
          {loading ? (
            <div className="space-y-2" aria-busy="true">
              {[0, 1, 2, 3, 4].map((idx) => (
                <div
                  key={idx}
                  className="h-14 rounded-ae-lg bg-tonal-surface-low animate-pulse motion-reduce:animate-none"
                />
              ))}
            </div>
          ) : loadError ? (
            <div className="rounded-ae-2xl bg-tonal-surface-low">
              <EmptyState
                icon={<Clock className="w-5 h-5 text-status-danger-fg" />}
                title={t('history.loadError')}
                action={
                  <button
                    type="button"
                    onClick={() => {
                      setLoading(true);
                      void load(false);
                    }}
                    className="aether-btn-secondary px-4 py-1.5"
                  >
                    {t('common.retry')}
                  </button>
                }
              />
            </div>
          ) : grouped.length === 0 ? (
            <div className="rounded-ae-2xl bg-tonal-surface-low">
              <EmptyState icon={<Clock className="w-5 h-5" />} title={t('history.empty')} />
            </div>
          ) : (
            <>
              <div style={{ height: historyVirtual.totalHeight, position: 'relative' }}>
                <div style={{ transform: `translateY(${historyVirtual.offsetY}px)` }}>
                  {historyVirtual.visibleItems.map(({ item: row, index }) => {
                    if (row.kind === 'header') {
                      return (
                        <div
                          key={row.key}
                          ref={(el) => historyVirtual.measureElement?.(index, el)}
                          className="py-1.5 pt-3 pb-1.5 bg-tonal-surface-lowest font-mono text-micro font-semibold text-tonal-teal px-1 flex items-center justify-between"
                        >
                          <span>{row.label}</span>
                          <span className="tabular-nums opacity-75">{row.count}</span>
                        </div>
                      );
                    }
                    const item = row.entry;
                    const ws =
                      !compact && effectiveScope === 'all'
                        ? workspaceMap.get(item.workspaceId ?? 'ws-default')
                        : undefined;
                    return (
                      <div
                        key={row.key}
                        ref={(el) => historyVirtual.measureElement?.(index, el)}
                        className="pb-1.5"
                      >
                        <HistoryEntryRow
                          item={item}
                          compact={compact}
                          showWorkspaceBadge={!compact && effectiveScope === 'all'}
                          workspace={ws}
                          isChecked={selectedIds.has(item.id)}
                          isConfirmingDomain={confirmDomainKey === item.id}
                          faviconFailed={Boolean(failedFavicons[item.id])}
                          lang={lang}
                          onToggleSelect={toggleSelectEntry}
                          onOpenUrl={openUrl}
                          onFaviconError={handleFaviconError}
                          onRequestDeleteDomain={handleRequestDeleteDomain}
                          onConfirmDeleteDomain={handleConfirmDeleteDomain}
                          onCancelDeleteDomain={handleCancelDeleteDomain}
                          onCopyUrl={handleCopyUrlRow}
                          onDeleteEntry={handleDeleteEntry}
                          t={t}
                        />
                      </div>
                    );
                  })}
                </div>
              </div>
              {hasMore && (
                <div className="flex justify-center pt-3 pb-1">
                  <button
                    type="button"
                    disabled={loadingMore}
                    onClick={() => void handleLoadMore()}
                    className="aether-btn-secondary px-4 py-1.5"
                  >
                    {t('common.loadMore')}
                  </button>
                </div>
              )}
            </>
          )}
        </div>
      </div>
    </div>
  );
};
