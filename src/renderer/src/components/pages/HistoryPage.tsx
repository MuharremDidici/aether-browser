import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Clock, Copy, ExternalLink, Globe, Search, Trash2 } from 'lucide-react';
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
  const { activeTabId } = useTabs();
  const { clearDataModalOpen, setClearDataModalOpen } = useOverlay();
  const { showToast } = useTelemetry();
  const { t } = useI18n();

  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [search, setSearch] = useState('');
  const wasClearModalOpenRef = useRef(false);

  const load = useCallback(async () => {
    try {
      const list = await api.history.query(search.trim() || undefined, 200);
      setEntries(list);
    } catch {
      setEntries([]);
    }
  }, [api, search]);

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

    for (const item of entries) {
      if (item.lastVisitedAt >= startOfToday) groups[0].items.push(item);
      else if (item.lastVisitedAt >= startOfYesterday) groups[1].items.push(item);
      else if (item.lastVisitedAt >= startOfWeek) groups[2].items.push(item);
      else groups[3].items.push(item);
    }
    return groups.filter((g) => g.items.length > 0);
  }, [entries, t]);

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

  return (
    <div className={`h-full flex flex-col bg-chrome-bg text-chrome ${compact ? 'p-3' : 'p-8'}`}>
      <div
        className={`${compact ? 'w-full' : 'max-w-4xl mx-auto w-full'} flex flex-col h-full gap-4`}
      >
        <div className="flex items-center justify-between gap-2">
          <h1 className="text-lg font-bold flex items-center gap-2">
            <Clock className="w-5 h-5 text-accent" />
            {t('history.title')}
          </h1>
          <button
            type="button"
            onClick={() => setClearDataModalOpen(true)}
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-rose-500/15 text-rose-400 hover:bg-rose-500/25 text-[12px] font-medium"
          >
            <Trash2 className="w-3.5 h-3.5" />
            {t('history.clearData')}
          </button>
        </div>

        <div className="flex items-center gap-2 h-9 px-3 rounded-xl bg-chrome-surface border border-chrome">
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
            grouped.map((g) => (
              <div key={g.label} className="space-y-1.5">
                <div className="text-[11px] font-semibold uppercase tracking-wider text-chrome-muted px-1">
                  {g.label}
                </div>
                {g.items.map((item) => (
                  <div
                    key={item.id}
                    onClick={() => openUrl(item.url)}
                    className="group flex items-center gap-3 px-3 py-2 rounded-xl bg-chrome-surface border border-chrome hover:border-accent/60 cursor-pointer"
                  >
                    <Globe className="w-4 h-4 text-chrome-muted shrink-0" />
                    <div className="flex-1 min-w-0">
                      <div className="text-[13px] font-medium truncate">
                        {item.title || item.url}
                      </div>
                      <div className="text-[11px] text-chrome-muted truncate">{item.url}</div>
                    </div>
                    <span className="text-[10px] text-chrome-muted tabular-nums shrink-0">
                      {new Date(item.lastVisitedAt).toLocaleTimeString([], {
                        hour: '2-digit',
                        minute: '2-digit',
                      })}
                    </span>
                    <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 shrink-0">
                      <button
                        type="button"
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
                        className="p-1 rounded hover:bg-rose-500/20 text-chrome-muted hover:text-rose-400"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  );
};
