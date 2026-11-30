import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { Clock, Globe, Search, Trash2, X } from 'lucide-react';
import type { HistoryEntry } from '@shared/types';
import { useBrowser } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';

export const HistoryPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const { api, activeTabId, showToast, setModalOverlayOpen } = useBrowser();
  const { t } = useI18n();
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [search, setSearch] = useState('');
  const [clearModalOpen, setClearModalOpen] = useState(false);

  useEffect(() => {
    setModalOverlayOpen(clearModalOpen);
    return () => setModalOverlayOpen(false);
  }, [clearModalOpen, setModalOverlayOpen]);
  const [clearRange, setClearRange] = useState<'hour' | 'day' | 'week' | 'all'>('day');
  const [clearCookies, setClearCookies] = useState(false);
  const [clearCache, setClearCache] = useState(true);

  const load = useCallback(async () => {
    try {
      const list = await api.history.query(search.trim() || undefined, 200);
      setEntries(list);
    } catch {
      setEntries([]);
    }
  }, [api, search]);

  useEffect(() => {
    const t = window.setTimeout(load, 100);
    return () => window.clearTimeout(t);
  }, [load]);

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
  }, [entries]);

  const openUrl = (url: string) => {
    if (activeTabId) api.tabs.navigate(activeTabId, url);
    else api.tabs.create({ url, activate: true });
  };

  const handleClearData = async () => {
    await api.history.clear(clearRange);
    if (clearCookies || clearCache) {
      await api.security.clearBrowsingData({ cookies: clearCookies, cache: clearCache });
    }
    setClearModalOpen(false);
    await load();
    showToast('Browsing data cleared');
  };

  return (
    <div className={`h-full flex flex-col bg-chrome-bg text-chrome ${compact ? 'p-3' : 'p-8'}`}>
      <div className={`${compact ? 'w-full' : 'max-w-4xl mx-auto w-full'} flex flex-col h-full gap-4`}>
        <div className="flex items-center justify-between gap-2">
          <h1 className="text-lg font-bold flex items-center gap-2">
            <Clock className="w-5 h-5 text-accent" />
            {t('history.title')}
          </h1>
          <button
            type="button"
            onClick={() => setClearModalOpen(true)}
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
              No history entries found.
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
                      <div className="text-[13px] font-medium truncate">{item.title || item.url}</div>
                      <div className="text-[11px] text-chrome-muted truncate">{item.url}</div>
                    </div>
                    <span className="text-[10px] text-chrome-muted tabular-nums shrink-0">
                      {new Date(item.lastVisitedAt).toLocaleTimeString([], {
                        hour: '2-digit',
                        minute: '2-digit',
                      })}
                    </span>
                    <button
                      type="button"
                      onClick={async (e) => {
                        e.stopPropagation();
                        await api.history.delete(item.id);
                        await load();
                      }}
                      className="p-1 rounded opacity-0 group-hover:opacity-100 hover:bg-rose-500/20 text-chrome-muted hover:text-rose-400"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                ))}
              </div>
            ))
          )}
        </div>
      </div>

      {/* Clear Browsing Data Modal */}
      {clearModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/60"
          onClick={() => setClearModalOpen(false)}
        >
          <div
            className="w-full max-w-sm mx-4 rounded-2xl bg-chrome-surface border border-chrome shadow-2xl p-5 space-y-4"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center justify-between">
              <h2 className="text-[15px] font-bold">Clear Browsing Data</h2>
              <button
                type="button"
                onClick={() => setClearModalOpen(false)}
                className="p-1 rounded hover:bg-chrome-hover"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <div className="space-y-2 text-[12px]">
              <label className="block text-chrome-muted">Time range</label>
              <select
                value={clearRange}
                onChange={(e) => setClearRange(e.target.value as typeof clearRange)}
                className="w-full px-3 py-2 rounded-xl bg-chrome-bg border border-chrome outline-none"
              >
                <option value="hour">Last hour</option>
                <option value="day">Last 24 hours</option>
                <option value="week">Last 7 days</option>
                <option value="all">All time</option>
              </select>

              <label className="flex items-center gap-2 pt-2 cursor-pointer">
                <input
                  type="checkbox"
                  checked={clearCache}
                  onChange={(e) => setClearCache(e.target.checked)}
                />
                Clear cached images & files
              </label>
              <label className="flex items-center gap-2 cursor-pointer">
                <input
                  type="checkbox"
                  checked={clearCookies}
                  onChange={(e) => setClearCookies(e.target.checked)}
                />
                Clear cookies & site data
              </label>
            </div>

            <div className="flex justify-end gap-2 pt-2">
              <button
                type="button"
                onClick={() => setClearModalOpen(false)}
                className="px-3.5 py-1.5 rounded-lg bg-chrome-elevated text-[12px]"
              >
                Cancel
              </button>
              <button
                type="button"
                onClick={handleClearData}
                className="px-3.5 py-1.5 rounded-lg bg-rose-600 text-white text-[12px] font-semibold"
              >
                Clear Data
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
