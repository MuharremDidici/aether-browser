import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Clock, Copy, ExternalLink, Globe, Lock, Search, Trash2 } from 'lucide-react';
import { TAB_GROUP_COLORS } from '@shared/constants';
import type { HistoryEntry } from '@shared/types';
import {
  useOverlay,
  useSettings,
  useTabs,
  useTelemetry,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';

export const HistoryPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const { api } = useSettings();
  const { activeTabId, workspaces, activeWorkspaceId, activeWorkspace } = useTabs();
  const { clearDataModalOpen, setClearDataModalOpen } = useOverlay();
  const { showToast } = useTelemetry();
  const { t } = useI18n();

  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [search, setSearch] = useState('');
  const [selectedScope, setSelectedScope] = useState<string>(activeWorkspaceId);
  const [visibleCount, setVisibleCount] = useState(100);
  const wasClearModalOpenRef = useRef(false);

  const isLockedToActive = Boolean(activeWorkspace?.strictIsolation || activeWorkspace?.isPrivate);

  useEffect(() => {
    setSelectedScope(activeWorkspaceId);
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
      // ignore
    }
  };

  const selectedWsObj = effectiveScope !== 'all' ? workspaceMap.get(effectiveScope) : undefined;

  const handleClearWorkspace = async () => {
    if (effectiveScope === 'all' || selectedWsObj?.isPrivate) return;
    await api.history.clear('all', effectiveScope);
    await load();
    showToast(
      t('history.clearedWorkspaceToast', { name: selectedWsObj?.name ?? effectiveScope }),
      'success'
    );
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
              <button
                type="button"
                onClick={handleClearWorkspace}
                className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-chrome-muted hover:text-chrome text-[12px] font-medium"
              >
                <Trash2 className="w-3.5 h-3.5" />
                {t('history.clearWorkspace')}
              </button>
            )}
            <button
              type="button"
              onClick={() => setClearDataModalOpen(true)}
              className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] hover:bg-rose-500/25 text-[12px] font-medium"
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
          <Search className="w-4 h-4 text-chrome-muted" />
          <input
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder={t('history.searchPlaceholder')}
            className="flex-1 bg-transparent text-[13px] outline-none placeholder:text-chrome-muted"
          />
        </div>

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
                  {g.items.map((item) => (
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
                      className="group flex items-center gap-3 px-3 py-2 rounded-xl bg-chrome-surface border border-chrome hover:border-accent/60 cursor-pointer"
                    >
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
                      <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus-within:opacity-100 shrink-0">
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
                              // ignore
                            }
                          }}
                          className="p-1 rounded hover:bg-rose-500/20 text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    </div>
                  ))}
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
