import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { BookMarked, CheckCircle2, Circle, Clock, Plus, Search, Trash2, X } from 'lucide-react';
import { useSettings, useTabsCore, useToast } from '../../store/useBrowserStore';
import { aetherExtras, type ReadingListItem } from '../../services/aetherClient';
import { useI18n } from '../../i18n';
import { isInternalUrl } from '../../utils/format';

type ReadingFilter = 'all' | 'unread';

function estimateReadingMinutes(item: ReadingListItem): number {
  const words = (item.title || '').trim().split(/\s+/).filter(Boolean).length;
  let pathSegments = 0;
  try {
    const u = new URL(item.url);
    pathSegments = u.pathname.split('/').filter(Boolean).length;
  } catch {
    pathSegments = 1;
  }
  const base = Math.max(2, Math.min(15, Math.round(2 + words * 0.45 + pathSegments * 1.1)));
  return base;
}

export const ReadingListPanel: React.FC = () => {
  const { api } = useSettings();
  const { showToast } = useToast();
  const { activeTab, activeTabId } = useTabsCore();
  const { t } = useI18n();
  const [items, setItems] = useState<ReadingListItem[]>([]);
  const [search, setSearch] = useState('');
  const [filter, setFilter] = useState<ReadingFilter>('all');

  const filteredItems = useMemo(() => {
    const q = search.trim().toLowerCase();
    return items.filter((item) => {
      if (filter === 'unread' && item.isRead) return false;
      if (!q) return true;
      return (
        item.title.toLowerCase().includes(q) ||
        item.url.toLowerCase().includes(q)
      );
    });
  }, [items, filter, search]);

  const load = useCallback(async () => {
    const list = await aetherExtras.readingList.list();
    setItems(list);
  }, []);

  useEffect(() => {
    load();
  }, [load]);

  const handleSaveCurrent = async () => {
    if (!activeTab || isInternalUrl(activeTab.url)) return;
    await aetherExtras.readingList.add({
      url: activeTab.url,
      title: activeTab.title || activeTab.url,
      favicon: activeTab.favicon,
    });
    await load();
    showToast(t('toolbar.saveReadingList'), 'success');
  };

  const openUrl = (url: string) => {
    if (activeTabId) api.tabs.navigate(activeTabId, url);
    else api.tabs.create({ url, activate: true });
  };

  return (
    <div className="h-full flex flex-col bg-chrome-bg text-chrome p-3 gap-3">
      <div className="flex items-center justify-between gap-2">
        <h2 className="text-[14px] font-bold flex items-center gap-2">
          <BookMarked className="w-4 h-4 text-accent" />
          {t('readingList.title')}
        </h2>
        <button
          type="button"
          disabled={!activeTab || isInternalUrl(activeTab.url)}
          onClick={handleSaveCurrent}
          className="flex items-center gap-1 px-2.5 py-1 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[11px] font-medium disabled:opacity-40"
        >
          <Plus className="w-3.5 h-3.5" />
          {t('readingList.saveCurrent')}
        </button>
      </div>

      {items.length > 0 && (
        <div className="space-y-2">
          <div className="flex items-center gap-2 h-8 px-2.5 rounded-xl bg-chrome-surface border border-chrome focus-within:border-accent">
            <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
            <input
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={t('readingList.searchPlaceholder')}
              aria-label={t('readingList.searchPlaceholder')}
              className="flex-1 min-w-0 bg-transparent text-[12px] outline-none placeholder:text-chrome-muted"
            />
            {search && (
              <button
                type="button"
                aria-label={t('common.clear')}
                title={t('common.clear')}
                onClick={() => setSearch('')}
                className="p-0.5 rounded-full hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
              >
                <X className="w-3 h-3" />
              </button>
            )}
          </div>
          <div className="flex items-center gap-1.5">
            {(['all', 'unread'] as const).map((pill) => (
              <button
                key={pill}
                type="button"
                onClick={() => setFilter(pill)}
                className={`h-6 px-2.5 rounded-full text-[11px] font-medium border transition-colors ${
                  filter === pill
                    ? 'bg-accent-soft border-accent text-chrome'
                    : 'bg-chrome-surface border-chrome text-chrome-muted hover:text-chrome'
                }`}
              >
                {pill === 'all' ? t('common.all') : t('readingList.unread')}
              </button>
            ))}
          </div>
        </div>
      )}

      <div className="flex-1 overflow-y-auto space-y-1.5">
        {items.length === 0 ? (
          <div className="text-center py-12 text-chrome-muted text-[12px] px-4">
            {t('readingList.empty')}
          </div>
        ) : filteredItems.length === 0 ? (
          <div className="text-center py-12 text-chrome-muted text-[12px] px-4">
            {t('readingList.noMatches')}
          </div>
        ) : (
          filteredItems.map((item) => {
            const estMin = estimateReadingMinutes(item);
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
                className={`group flex items-start gap-2.5 p-2.5 rounded-xl bg-chrome-surface border border-chrome hover:border-accent/60 cursor-pointer ${
                  item.isRead ? 'opacity-65' : ''
                }`}
              >
                <button
                  type="button"
                  aria-label={item.isRead ? t('readingList.read') : t('readingList.unread')}
                  title={item.isRead ? t('readingList.read') : t('readingList.unread')}
                  onClick={async (e) => {
                    e.stopPropagation();
                    await aetherExtras.readingList.toggleRead(item.id);
                    await load();
                  }}
                  className="mt-0.5 text-chrome-muted hover:text-[var(--aether-success-fg)] shrink-0"
                >
                  {item.isRead ? (
                    <CheckCircle2 className="w-4 h-4 text-[var(--aether-success-fg)]" />
                  ) : (
                    <Circle className="w-4 h-4" />
                  )}
                </button>
                <div className="flex-1 min-w-0">
                  <div className={`text-[12px] font-medium truncate ${item.isRead ? 'line-through' : ''}`}>
                    {item.title}
                  </div>
                  <div className="flex items-center gap-1.5 mt-0.5">
                    <span className="text-[10px] text-chrome-muted truncate flex-1 min-w-0">
                      {item.url}
                    </span>
                    <span className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded-md bg-chrome-bg border border-chrome text-[9px] font-medium text-chrome-muted shrink-0 tabular-nums">
                      <Clock className="w-2.5 h-2.5" />
                      {t('readingList.estTime', { min: estMin })}
                    </span>
                  </div>
                </div>
                <button
                  type="button"
                  aria-label={t('common.delete')}
                  onClick={async (e) => {
                    e.stopPropagation();
                    await aetherExtras.readingList.delete(item.id);
                    await load();
                  }}
                  className="p-1 rounded opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 hover:bg-rose-500/20 text-chrome-muted hover:text-[var(--aether-danger-fg)] shrink-0"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </div>
            );
          })
        )}
      </div>
    </div>
  );
};
