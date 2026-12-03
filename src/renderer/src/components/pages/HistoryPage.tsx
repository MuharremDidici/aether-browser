import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Clock, Copy, ExternalLink, FilterX, Globe, Lock, Search, Trash2, X } from 'lucide-react';
import { TAB_GROUP_COLORS } from '@shared/constants';
import type { HistoryEntry } from '@shared/types';
import {
  useOverlay,
  useSettings,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { getHostname, isInternalUrl } from '../../utils/format';

export const HistoryPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const { api } = useSettings();
  const { activeTabId, workspaces, activeWorkspaceId, activeWorkspace } = useTabsCore();
  const { clearDataModalOpen, setClearDataModalOpen } = useOverlay();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [search, setSearch] = useState('');
  const [selectedScope, setSelectedScope] = useState<string>(activeWorkspaceId);
  const [visibleCount, setVisibleCount] = useState(100);
  const [confirmClearWs, setConfirmClearWs] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [confirmDomainKey, setConfirmDomainKey] = useState<string | null>(null);
  const wasClearModalOpenRef = useRef(false);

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
    try {
      const wsParam = effectiveScope === 'all' ? null : effectiveScope;
      const list = await api.history.query(search.trim() || undefined, 500, wsParam);
      setEntries(list);
      const validIds = new Set(list.map((item) => item.id));
      setSelectedIds((prev) => {
        if (prev.size === 0) return prev;
        const next = new Set<string>();
        for (const id of prev) {
          if (validIds.has(id)) next.add(id);
        }
        return next.size === prev.size ? prev : next;
      });
    } catch {
      setEntries([]);
    }
  }, [api, search, effectiveScope]);

  useEffect(() => {
    setVisibleCount(100);
  }, [search, effectiveScope]);

  useEffect(() => {
    const timer = window.setTimeout(load, 100);
    return () => window.clearTimeout(timer);
  }, [load]);

  // Refresh history right after the unified ClearDataModal closes
  useEffect(() => {
    if (wasClearModalOpenRef.current && !clearDataModalOpen) {
      load();
    }
    wasClearModalOpenRef.current = clearDataModalOpen;
  }, [clearDataModalOpen, load]);

  const visibleEntries = useMemo(() => entries.slice(0, visibleCount), [entries, visibleCount]);

  const grouped = useMemo(() => {
    const now = new Date();
    const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
    const startOfYesterday = startOfToday - 86_400_000;
    const startOfWeek = startOfToday - 7 * 86_400_000;

    const groups: { label: string; items: HistoryEntry[] }[] = [
      { label: t('history.today'), items: [] },
      { label: t('history.yesterday'), items: [] },
      { label: t('history.last7Days'), items: [] },
      { label: t('history.older'), items: [] },
    ];

    for (const item of visibleEntries) {
      if (item.lastVisitedAt >= startOfToday) groups[0].items.push(item);
      else if (item.lastVisitedAt >= startOfYesterday) groups[1].items.push(item);
      else if (item.lastVisitedAt >= startOfWeek) groups[2].items.push(item);
      else groups[3].items.push(item);
    }
    return groups.filter((g) => g.items.length > 0);
  }, [visibleEntries, t]);

  const openUrl = (url: string) => {
    if (activeTabId) api.tabs.navigate(activeTabId, url);
    else api.tabs.create({ url, activate: true });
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
    visibleEntries.length > 0 && visibleEntries.every((item) => selectedIds.has(item.id));

  const toggleSelectEntry = (id: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const handleToggleSelectAll = () => {
    if (allVisibleSelected || selectedIds.size > 0) {
      setSelectedIds(new Set());
    } else {
      setSelectedIds(new Set(visibleEntries.map((item) => item.id)));
    }
  };

  const handleDeleteSelected = async () => {
    if (selectedIds.size === 0) return;
    const ids = Array.from(selectedIds);
    try {
      const deleted = await api.history.deleteBatch(ids);
      setSelectedIds(new Set());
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
      const deleted = await api.history.deleteDomain(host);
      await load();
      showToast(t('history.deletedDomainToast', { count: deleted, domain: host }), 'info');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  return (
    <div className={`h-full flex flex-col bg-chrome-bg text-chrome ${compact ? 'p-3' : 'p-8'}`}>
      <div
        className={`${compact ? 'w-full' : 'max-w-4xl mx-auto w-full'} flex flex-col h-full gap-4`}
      >
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <h1 className="text-lg font-bold flex items-center gap-2">
            <Clock className="w-5 h-5 text-accent" />
            {t('history.title')}
          </h1>
          <div className="flex items-center gap-2">
            {effectiveScope !== 'all' && !selectedWsObj?.isPrivate && (
              confirmClearWs ? (
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={async () => {
                      setConfirmClearWs(false);
                      await handleClearWorkspace();
                    }}
                    className="px-2.5 py-1.5 rounded-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-fg)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[12px] font-semibold"
                  >
                    {t('common.confirm')}
                  </button>
                  <button
                    type="button"
                    onClick={() => setConfirmClearWs(false)}
                    className="px-2.5 py-1.5 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[12px]"
                  >
                    {t('common.cancel')}
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  onClick={() => setConfirmClearWs(true)}
                  className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-chrome-muted hover:text-chrome text-[12px] font-medium"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  {t('history.clearWorkspace')}
                </button>
              )
            )}
            <button
              type="button"
              onClick={() => setClearDataModalOpen(true)}
              className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[12px] font-medium"
            >
              <Trash2 className="w-3.5 h-3.5" />
              {t('history.clearData')}
            </button>
          </div>
        </div>

        {/* Workspace Hybrid Filter Pills / Strict Isolation Notice */}
        {isLockedToActive ? (
          <div className="flex items-center gap-2 px-3 py-2 rounded-xl bg-[var(--aether-warning-bg)] border border-amber-500/30 text-[12px] text-[var(--aether-warning-fg)]">
            <Lock className="w-3.5 h-3.5 shrink-0" />
            <span className="truncate">{t('history.strictIsolationNotice')}</span>
            {activeWorkspace && (
              <span className="ml-auto flex items-center gap-1.5 px-2 py-0.5 rounded-full bg-chrome-surface border border-chrome text-[11px] text-chrome shrink-0">
                <span
                  className="w-2 h-2 rounded-full"
                  style={{ backgroundColor: TAB_GROUP_COLORS[activeWorkspace.color]?.hex ?? '#6366f1' }}
                />
                {activeWorkspace.name}
              </span>
            )}
          </div>
        ) : (
          <div className="flex items-center gap-1.5 flex-wrap">
            {visibleFilterWorkspaces.map((ws) => {
              const active = effectiveScope === ws.id;
              return (
                <button
                  key={ws.id}
                  type="button"
                  onClick={() => setSelectedScope(ws.id)}
                  className={`flex items-center gap-1.5 h-7 px-2.5 rounded-full text-[11px] font-medium border transition-colors ${
                    active
                      ? 'bg-accent-soft border-accent text-chrome'
                      : 'bg-chrome-surface border-chrome text-chrome-muted hover:text-chrome'
                  }`}
                >
                  <span
                    className="w-2 h-2 rounded-full shrink-0"
                    style={{ backgroundColor: TAB_GROUP_COLORS[ws.color]?.hex ?? '#6366f1' }}
                  />
                  <span>{ws.name}</span>
                </button>
              );
            })}
            <button
              type="button"
              onClick={() => setSelectedScope('all')}
              className={`flex items-center gap-1.5 h-7 px-2.5 rounded-full text-[11px] font-medium border transition-colors ${
                effectiveScope === 'all'
                  ? 'bg-accent-soft border-accent text-chrome'
                  : 'bg-chrome-surface border-chrome text-chrome-muted hover:text-chrome'
              }`}
            >
              <Globe className="w-3 h-3" />
              <span>{t('history.allWorkspaces')}</span>
            </button>
          </div>
        )}

        <div className="flex items-center gap-2 h-9 px-3 rounded-xl bg-chrome-surface border border-chrome focus-within:border-accent">
          <Search className="w-4 h-4 text-chrome-muted shrink-0" />
          <input
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder={t('history.searchPlaceholder')}
            aria-label={t('history.searchPlaceholder')}
            className="flex-1 bg-transparent text-[13px] outline-none placeholder:text-chrome-muted"
          />
          {search && (
            <button
              type="button"
              aria-label={t('common.clear')}
              title={t('common.clear')}
              onClick={() => setSearch('')}
              className="p-0.5 rounded-full hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          )}
        </div>

        {visibleEntries.length > 0 && (
          <div className="flex items-center justify-between gap-2 flex-wrap px-1">
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={handleToggleSelectAll}
                className="px-2.5 py-1 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[11px] font-medium text-chrome"
              >
                {selectedIds.size > 0 ? t('history.clearSelection') : t('history.selectAll')}
              </button>
              {selectedIds.size > 0 && (
                <button
                  type="button"
                  onClick={() => void handleDeleteSelected()}
                  className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[11px] font-semibold"
                >
                  <Trash2 className="w-3 h-3" />
                  {t('history.deleteSelected', { count: selectedIds.size })}
                </button>
              )}
            </div>
          </div>
        )}

        <div className="flex-1 overflow-y-auto space-y-5">
          {grouped.length === 0 ? (
            <div className="text-center py-12 text-chrome-muted text-[13px]">
              {t('history.empty')}
            </div>
          ) : (
            <>
              {grouped.map((g) => (
                <div key={g.label} className="space-y-1.5">
                  <div className="text-[11px] font-semibold uppercase tracking-wider text-chrome-muted px-1">
                    {g.label}
                  </div>
                  {g.items.map((item) => {
                    const host = isInternalUrl(item.url) ? '' : getHostname(item.url).toLowerCase();
                    const isChecked = selectedIds.has(item.id);
                    const isConfirmingDomain = confirmDomainKey === item.id;
                    return (
                      <div
                        key={item.id}
                        role="button"
                        tabIndex={0}
                        onClick={() => openUrl(item.url)}
                        onKeyDown={(e) => {
                          if (e.key === 'Enter' || e.key === ' ') {
                            if (e.target !== e.currentTarget) return;
                            e.preventDefault();
                            openUrl(item.url);
                          }
                        }}
                        className={`group flex items-center gap-3 px-3 py-2 rounded-xl bg-chrome-surface border hover:border-accent/60 cursor-pointer ${
                          isChecked ? 'border-accent bg-accent-soft/40' : 'border-chrome'
                        }`}
                      >
                        <input
                          type="checkbox"
                          checked={isChecked}
                          aria-label={`${t('history.selectEntry')}: ${item.title || item.url}`}
                          onClick={(e) => e.stopPropagation()}
                          onChange={() => toggleSelectEntry(item.id)}
                          className="accent-[var(--aether-accent)] w-3.5 h-3.5 shrink-0 cursor-pointer"
                        />
                        {item.favicon ? (
                          <img
                            src={item.favicon}
                            alt=""
                            className="w-4 h-4 rounded-sm shrink-0 object-contain"
                            onError={(e) => {
                              e.currentTarget.style.display = 'none';
                            }}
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
                        {effectiveScope === 'all' &&
                          (() => {
                            const ws = workspaceMap.get(item.workspaceId ?? 'ws-default');
                            if (!ws) return null;
                            return (
                              <span className="flex items-center gap-1 px-2 py-0.5 rounded-full bg-chrome-bg border border-chrome text-[10px] text-chrome-muted shrink-0">
                                <span
                                  className="w-1.5 h-1.5 rounded-full shrink-0"
                                  style={{ backgroundColor: TAB_GROUP_COLORS[ws.color]?.hex ?? '#6366f1' }}
                                />
                                {ws.name}
                              </span>
                            );
                          })()}
                        <span className="text-[10px] text-chrome-muted tabular-nums shrink-0">
                          {new Date(item.lastVisitedAt).toLocaleTimeString([], {
                            hour: '2-digit',
                            minute: '2-digit',
                          })}
                        </span>
                        <div
                          className={`flex items-center gap-0.5 shrink-0 ${
                            isConfirmingDomain
                              ? 'opacity-100'
                              : 'opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus-within:opacity-100'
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
                                  className="px-2 py-0.5 rounded-md bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-fg)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[10px] font-semibold"
                                >
                                  {t('common.confirm')}
                                </button>
                                <button
                                  type="button"
                                  onClick={() => setConfirmDomainKey(null)}
                                  className="px-2 py-0.5 rounded-md bg-chrome-bg border border-chrome hover:bg-chrome-hover text-[10px]"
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
                          <button
                            type="button"
                            aria-label={t('bookmarks.openNewTab')}
                            title={t('bookmarks.openNewTab')}
                            onClick={(e) => {
                              e.stopPropagation();
                              api.tabs.create({ url: item.url, activate: false });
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
                              copyUrl(item.url);
                            }}
                            className="p-1 rounded hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                          >
                            <Copy className="w-3.5 h-3.5" />
                          </button>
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
              ))}
              {entries.length > visibleCount && (
                <div className="flex justify-center pt-2">
                  <button
                    type="button"
                    onClick={() => setVisibleCount((c) => c + 100)}
                    className="px-4 py-1.5 rounded-xl bg-chrome-surface border border-chrome hover:border-accent text-[12px] font-medium text-chrome-muted hover:text-chrome"
                  >
                    {t('common.loadMore')} ({entries.length - visibleCount})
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
