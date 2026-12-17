import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Clock, Copy, ExternalLink, FilterX, Globe, Lock, Search, Trash2, X } from 'lucide-react';
import type { HistoryEntry } from '@shared/types';
import {
  useApi,
  useOverlayCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { formatTime, getHostname, isInternalUrl, isSafeChromeImageSrc } from '../../utils/format';
import { openUrlInBrowser } from '../../utils/navigation';
import { useVirtualList } from '../../hooks/useVirtualList';
import { getGroupColorHex } from '../../utils/theme';
import { Checkbox } from '../Checkbox';
import { getLocalizedWorkspaceName } from '../TabItem';

const HISTORY_PAGE_SIZE = 50;

type HistoryVirtualRow =
  | { kind: 'header'; key: string; label: string; count: number }
  | { kind: 'entry'; key: string; entry: HistoryEntry };

export const HistoryPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const api = useApi();
  const { activeTab, activeTabId, workspaces, activeWorkspaceId, activeWorkspace } = useTabsCore();
  const { clearDataModalOpen, setClearDataModalOpen } = useOverlayCore();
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
  const wasClearModalOpenRef = useRef(false);
  const querySeqRef = useRef(0);
  const loadedLimitRef = useRef(HISTORY_PAGE_SIZE);
  const entriesRef = useRef<HistoryEntry[]>(entries);
  entriesRef.current = entries;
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

  const load = useCallback(async () => {
    const seq = ++querySeqRef.current;
    loadedLimitRef.current = HISTORY_PAGE_SIZE;
    setLoadError(false);
    try {
      const wsParam = effectiveScope === 'all' ? null : effectiveScope;
      const list = await api.history.query(
        search.trim() || undefined,
        HISTORY_PAGE_SIZE + 1,
        wsParam
      );
      if (querySeqRef.current !== seq) return;
      setHasMore(list.length > HISTORY_PAGE_SIZE);
      const trimmed = list.slice(0, HISTORY_PAGE_SIZE);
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
  }, [api, search, effectiveScope]);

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
      const trimmed = list.slice(0, nextLimit);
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
      setLoadingMore(false);
    }
  }, [api, effectiveScope, hasMore, loadingMore, search, showToast, t]);

  useEffect(() => {
    setConfirmDeleteSelected(false);
  }, [search, effectiveScope]);

  useEffect(() => {
    const timer = window.setTimeout(() => void load(), 100);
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
          const recentIds = new Set(recent.map((r) => r.id));
          const tail = current.filter((item) => !recentIds.has(item.id));
          return [...recent, ...tail];
        });
      } catch {
        // ignore background live-refresh failure
      }
    }, 250);
    return () => window.clearTimeout(timer);
  }, [activeTab?.id, activeTab?.url, activeTab?.isLoading, api, effectiveScope, search]);

  // Refresh history right after the unified ClearDataModal closes
  useEffect(() => {
    if (wasClearModalOpenRef.current && !clearDataModalOpen) {
      void load();
    }
    wasClearModalOpenRef.current = clearDataModalOpen;
  }, [clearDataModalOpen, load]);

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

  const historyVirtual = useVirtualList<HistoryVirtualRow>({
    items: virtualRows,
    itemHeight: 56,
    overscan: 6,
  });

  const openUrl = (url: string, background = false) => {
    void openUrlInBrowser(api, url, {
      activeTabId,
      background,
      onError: () => showToast(t('common.actionFailed'), 'error'),
    });
  };

  const copyUrl = async (url: string) => {
    try {
      await navigator.clipboard.writeText(url);
      showToast(t('bookmarks.copyUrl'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const selectedWsObj = effectiveScope !== 'all' ? workspaceMap.get(effectiveScope) : undefined;

  const handleClearWorkspace = async () => {
    if (effectiveScope === 'all' || selectedWsObj?.isPrivate) return;
    try {
      await api.history.clear('all', effectiveScope);
      setSelectedIds(new Set());
      setConfirmDeleteSelected(false);
      await load();
      showToast(
        t('history.clearedWorkspaceToast', { name: selectedWsObj?.name ?? effectiveScope }),
        'success'
      );
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const allVisibleSelected =
    entries.length > 0 && entries.every((item) => selectedIds.has(item.id));

  const toggleSelectEntry = (id: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
    setConfirmDeleteSelected(false);
  };

  const handleToggleSelectAll = () => {
    setConfirmDeleteSelected(false);
    if (allVisibleSelected || selectedIds.size > 0) {
      setSelectedIds(new Set());
    } else {
      setSelectedIds(new Set(entries.map((item) => item.id)));
    }
  };

  const handleDeleteSelected = async () => {
    if (selectedIds.size === 0) return;
    const ids = Array.from(selectedIds);
    try {
      const deleted = await api.history.deleteBatch(ids);
      setSelectedIds(new Set());
      setConfirmDeleteSelected(false);
      await load();
      showToast(t('history.deletedBatchToast', { count: deleted || ids.length }), 'info');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleDeleteDomain = async (host: string) => {
    if (!host) return;
    setConfirmDomainKey(null);
    try {
      const deleted = await api.history.deleteDomain(
        host,
        effectiveScope === 'all' ? null : effectiveScope
      );
      await load();
      showToast(t('history.deletedDomainToast', { count: deleted, domain: host }), 'info');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  return (
    <div className={`h-full flex flex-col bg-[var(--aether-tonal-surface-lowest)] text-chrome ${compact ? 'p-3' : 'p-6 sm:p-8'}`}>
      <div
        className={`${compact ? 'w-full' : 'max-w-4xl mx-auto w-full'} flex flex-col h-full gap-4 min-h-0`}
      >
        <div className="flex items-center justify-between gap-2.5 flex-wrap shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="w-9 h-9 rounded-[12px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center shrink-0">
              <Clock className="w-4 h-4" />
            </div>
            <h1 className="font-display text-[22px] font-bold tracking-[-0.025em] truncate">
              {t('history.title')}
            </h1>
            {entries.length > 0 && (
              <span className="px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-surface-low)] text-[11px] font-mono text-[var(--aether-tonal-teal)] tabular-nums">
                {entries.length}
              </span>
            )}
          </div>
          <div className="flex items-center gap-2 flex-wrap">
            {effectiveScope !== 'all' && !selectedWsObj?.isPrivate && (
              confirmClearWs ? (
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={async () => {
                      setConfirmClearWs(false);
                      await handleClearWorkspace();
                    }}
                    className="px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[12px] font-semibold"
                  >
                    {t('common.confirm')}
                  </button>
                  <button
                    type="button"
                    onClick={() => setConfirmClearWs(false)}
                    className="px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-[12px]"
                  >
                    {t('common.cancel')}
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  onClick={() => setConfirmClearWs(true)}
                  className="flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome text-[12px] font-medium"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  {t('history.clearWorkspace')}
                </button>
              )
            )}
            <button
              type="button"
              onClick={() => setClearDataModalOpen(true)}
              className="flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[12px] font-semibold"
            >
              <Trash2 className="w-3.5 h-3.5" />
              {t('history.clearData')}
            </button>
          </div>
        </div>

        {/* Workspace Hybrid Filter Pills / Strict Isolation Notice */}
        {isLockedToActive ? (
          <div className="flex items-center gap-2 px-3.5 py-2.5 rounded-[14px] bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[12px] text-[var(--aether-warning-fg)] shrink-0">
            <Lock className="w-3.5 h-3.5 shrink-0" />
            <span className="truncate">{t('history.strictIsolationNotice')}</span>
            {activeWorkspace && (
              <span className="ml-auto flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11px] text-chrome shrink-0">
                <span
                  className="w-2 h-2 rounded-full"
                  style={{ backgroundColor: getGroupColorHex(activeWorkspace.color) }}
                />
                {getLocalizedWorkspaceName(activeWorkspace, t)}
              </span>
            )}
          </div>
        ) : (
          <div className="flex items-center gap-1.5 flex-wrap shrink-0">
            {visibleFilterWorkspaces.map((ws) => {
              const active = effectiveScope === ws.id;
              return (
                <button
                  key={ws.id}
                  type="button"
                  aria-pressed={active}
                  onClick={() => setSelectedScope(ws.id)}
                  className={`flex items-center gap-1.5 h-7 px-3 rounded-full text-[11px] font-medium transition-colors ${
                    active
                      ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-semibold'
                      : 'bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome'
                  }`}
                >
                  <span
                    className="w-2 h-2 rounded-full shrink-0"
                    style={{ backgroundColor: getGroupColorHex(ws.color) }}
                  />
                  <span>{getLocalizedWorkspaceName(ws, t)}</span>
                </button>
              );
            })}
            <button
              type="button"
              aria-pressed={effectiveScope === 'all'}
              onClick={() => setSelectedScope('all')}
              className={`flex items-center gap-1.5 h-7 px-3 rounded-full text-[11px] font-medium transition-colors ${
                effectiveScope === 'all'
                  ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-semibold'
                  : 'bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome'
              }`}
            >
              <Globe className="w-3 h-3" />
              <span>{t('history.allWorkspaces')}</span>
            </button>
          </div>
        )}

        <div className="flex items-center gap-2 h-10 px-3.5 rounded-[12px] bg-[var(--aether-tonal-surface-low)] border border-transparent focus-within:bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] focus-within:border-accent focus-within:shadow-[var(--aether-shadow-rest)] shrink-0">
          <Search className="w-4 h-4 text-chrome-muted shrink-0" />
          <input
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder={t('history.searchPlaceholder')}
            aria-label={t('history.searchPlaceholder')}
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

        {entries.length > 0 && (
          <div className="flex items-center justify-between gap-2 flex-wrap px-1 shrink-0">
            <div className="flex items-center gap-2 flex-wrap">
              <button
                type="button"
                onClick={handleToggleSelectAll}
                className="px-3 py-1 rounded-[10px] bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-[11px] font-medium text-chrome"
              >
                {selectedIds.size > 0 ? t('history.clearSelection') : t('history.selectAll')}
              </button>
              {selectedIds.size > 0 &&
                (confirmDeleteSelected ? (
                  <div className="inline-flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => void handleDeleteSelected()}
                      className="px-2.5 py-1 rounded-[10px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[11px] font-semibold"
                    >
                      {t('common.confirm')} ({selectedIds.size})
                    </button>
                    <button
                      type="button"
                      onClick={() => setConfirmDeleteSelected(false)}
                      className="px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-surface-low)] text-[11px]"
                    >
                      {t('common.cancel')}
                    </button>
                  </div>
                ) : (
                  <button
                    type="button"
                    onClick={() => setConfirmDeleteSelected(true)}
                    className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-[10px] bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[11px] font-semibold"
                  >
                    <Trash2 className="w-3 h-3" />
                    {t('history.deleteSelected', { count: selectedIds.size })}
                  </button>
                ))}
            </div>
          </div>
        )}

        <div
          ref={historyVirtual.containerRef}
          onScroll={historyVirtual.onScroll}
          className="flex-1 overflow-y-auto min-h-0"
        >
          {loading ? (
            <div className="space-y-2" aria-busy="true">
              {[0, 1, 2, 3, 4].map((idx) => (
                <div
                  key={idx}
                  className="h-14 rounded-[14px] bg-[var(--aether-tonal-surface-low)] animate-pulse"
                />
              ))}
            </div>
          ) : loadError ? (
            <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] text-center py-14 px-6 space-y-3">
              <div className="w-11 h-11 mx-auto rounded-[14px] bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] flex items-center justify-center">
                <Clock className="w-5 h-5" />
              </div>
              <div className="text-[13.5px] font-semibold text-chrome">{t('history.loadError')}</div>
              <button
                type="button"
                onClick={() => {
                  setLoading(true);
                  void load();
                }}
                className="px-4 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium text-chrome"
              >
                {t('common.retry')}
              </button>
            </div>
          ) : grouped.length === 0 ? (
            <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] text-center py-14 px-6 space-y-2.5">
              <div className="w-11 h-11 mx-auto rounded-[14px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
                <Clock className="w-5 h-5" />
              </div>
              <div className="text-[13.5px] font-semibold text-chrome">{t('history.empty')}</div>
            </div>
          ) : (
            <>
              <div style={{ height: historyVirtual.totalHeight, position: 'relative' }}>
                <div
                  style={{ transform: `translateY(${historyVirtual.offsetY}px)` }}
                  className="space-y-1.5"
                >
                  {historyVirtual.visibleItems.map(({ item: row }) => {
                    if (row.kind === 'header') {
                      return (
                        <div
                          key={row.key}
                          className="py-1.5 pt-3 bg-[var(--aether-tonal-surface-lowest)] font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)] px-1 flex items-center justify-between"
                        >
                          <span>{row.label}</span>
                          <span className="tabular-nums opacity-75">{row.count}</span>
                        </div>
                      );
                    }
                    const item = row.entry;
                    const host = isInternalUrl(item.url) ? '' : getHostname(item.url).toLowerCase();
                    const isChecked = selectedIds.has(item.id);
                    const isConfirmingDomain = confirmDomainKey === item.id;
                    const showFavicon = isSafeChromeImageSrc(item.favicon) && !failedFavicons[item.id];
                    return (
                      <div
                        key={item.id}
                        className={`group flex items-center gap-2.5 px-3.5 py-2.5 rounded-[14px] transition-colors ${
                          isChecked
                            ? 'bg-[var(--aether-tonal-surface)] ring-2 ring-[var(--aether-tonal-indigo)]'
                            : 'bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)]'
                        }`}
                      >
                        <Checkbox
                          checked={isChecked}
                          ariaLabel={`${t('history.selectEntry')}: ${item.title || item.url}`}
                          onChange={() => toggleSelectEntry(item.id)}
                        />
                        <button
                          type="button"
                          onClick={(e) => openUrl(item.url, e.ctrlKey || e.metaKey)}
                          onAuxClick={(e) => {
                            if (e.button === 1) {
                              e.preventDefault();
                              openUrl(item.url, true);
                            }
                          }}
                          className="flex-1 min-w-0 flex items-center gap-2.5 text-left cursor-pointer rounded-lg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent-ring)]"
                        >
                          {showFavicon && item.favicon ? (
                            <img
                              src={item.favicon}
                              alt=""
                              className="w-4 h-4 rounded-sm shrink-0 object-contain"
                              onError={() =>
                                setFailedFavicons((prev) => ({ ...prev, [item.id]: true }))
                              }
                            />
                          ) : (
                            <Globe className="w-4 h-4 text-chrome-muted shrink-0" />
                          )}
                          <div className="flex-1 min-w-0">
                            <div className="text-[13px] font-medium truncate">
                              {item.title || item.url}
                            </div>
                            <div className="text-[11px] text-chrome-muted truncate">{item.url}</div>
                          </div>
                        </button>
                        {!compact &&
                          effectiveScope === 'all' &&
                          (() => {
                            const ws = workspaceMap.get(item.workspaceId ?? 'ws-default');
                            if (!ws) return null;
                            return (
                              <span className="flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11px] text-chrome-muted shrink-0">
                                <span
                                  className="w-1.5 h-1.5 rounded-full shrink-0"
                                  style={{ backgroundColor: getGroupColorHex(ws.color) }}
                                />
                                {getLocalizedWorkspaceName(ws, t)}
                              </span>
                            );
                          })()}
                        {item.visitCount > 1 && !compact && (
                          <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[10.5px] font-mono text-[var(--aether-tonal-teal)] tabular-nums shrink-0">
                            {item.visitCount}×
                          </span>
                        )}
                        <span className="text-[11px] text-chrome-muted tabular-nums shrink-0">
                          {formatTime(item.lastVisitedAt, lang, {
                            hour: '2-digit',
                            minute: '2-digit',
                          })}
                        </span>
                        <div
                          className={`flex items-center gap-0.5 shrink-0 ${
                            isConfirmingDomain
                              ? 'opacity-100'
                              : 'opacity-70 sm:opacity-0 sm:group-hover:opacity-100 group-focus-within:opacity-100 focus-within:opacity-100'
                          }`}
                        >
                          {host && (
                            isConfirmingDomain ? (
                              <div
                                className="inline-flex items-center gap-1 mr-1"
                                onClick={(e) => e.stopPropagation()}
                              >
                                <button
                                  type="button"
                                  onClick={() => void handleDeleteDomain(host)}
                                  className="px-2 py-0.5 rounded-md bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[11px] font-semibold"
                                >
                                  {t('common.confirm')}
                                </button>
                                <button
                                  type="button"
                                  onClick={() => setConfirmDomainKey(null)}
                                  className="px-2 py-0.5 rounded-md bg-chrome-bg border border-chrome hover:bg-chrome-hover text-[11px]"
                                >
                                  {t('common.cancel')}
                                </button>
                              </div>
                            ) : (
                              <button
                                type="button"
                                aria-label={t('history.deleteDomain', { domain: host })}
                                title={t('history.deleteDomain', { domain: host })}
                                onClick={(e) => {
                                  e.stopPropagation();
                                  setConfirmDomainKey(item.id);
                                }}
                                className="p-1 rounded hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                              >
                                <FilterX className="w-3.5 h-3.5" />
                              </button>
                            )
                          )}
                          {!compact && (
                            <>
                              <button
                                type="button"
                                aria-label={t('bookmarks.openNewTab')}
                                title={t('bookmarks.openNewTab')}
                                onClick={(e) => {
                                  e.stopPropagation();
                                  openUrl(item.url, true);
                                }}
                                className="p-1 rounded hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                              >
                                <ExternalLink className="w-3.5 h-3.5" />
                              </button>
                              <button
                                type="button"
                                aria-label={t('bookmarks.copyUrl')}
                                title={t('bookmarks.copyUrl')}
                                onClick={(e) => {
                                  e.stopPropagation();
                                  void copyUrl(item.url);
                                }}
                                className="p-1 rounded hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                              >
                                <Copy className="w-3.5 h-3.5" />
                              </button>
                            </>
                          )}
                          <button
                            type="button"
                            aria-label={t('common.delete')}
                            title={t('common.delete')}
                            onClick={async (e) => {
                              e.stopPropagation();
                              try {
                                await api.history.delete(item.id);
                                await load();
                              } catch {
                                showToast(t('common.actionFailed'), 'error');
                              }
                            }}
                            className="p-1 rounded hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </div>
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
                    className="px-4 py-1.5 rounded-[12px] bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-[12px] font-medium text-chrome-muted hover:text-chrome disabled:opacity-50"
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
