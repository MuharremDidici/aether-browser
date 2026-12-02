import React, { useCallback, useEffect, useState } from 'react';
import { BookMarked, CheckCircle2, Circle, Plus, Trash2 } from 'lucide-react';
import { useSettings, useTabs, useTelemetry } from '../../store/useBrowserStore';
import { aetherExtras, type ReadingListItem } from '../../services/aetherClient';
import { useI18n } from '../../i18n';
import { isInternalUrl } from '../../utils/format';

export const ReadingListPanel: React.FC = () => {
  const { api } = useSettings();
  const { showToast } = useTelemetry();
  const { activeTab, activeTabId } = useTabs();
  const { t } = useI18n();
  const [items, setItems] = useState<ReadingListItem[]>([]);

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
          className="flex items-center gap-1 px-2.5 py-1 rounded-lg bg-accent text-white text-[11px] font-medium disabled:opacity-40"
        >
          <Plus className="w-3.5 h-3.5" />
          {t('readingList.saveCurrent')}
        </button>
      </div>

      <div className="flex-1 overflow-y-auto space-y-1.5">
        {items.length === 0 ? (
          <div className="text-center py-12 text-chrome-muted text-[12px] px-4">
            {t('readingList.empty')}
          </div>
        ) : (
          items.map((item) => (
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
                className="mt-0.5 text-chrome-muted hover:text-emerald-400 shrink-0"
              >
                {item.isRead ? (
                  <CheckCircle2 className="w-4 h-4 text-emerald-400" />
                ) : (
                  <Circle className="w-4 h-4" />
                )}
              </button>
              <div className="flex-1 min-w-0">
                <div className={`text-[12px] font-medium truncate ${item.isRead ? 'line-through' : ''}`}>
                  {item.title}
                </div>
                <div className="text-[10px] text-chrome-muted truncate">{item.url}</div>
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
          ))
        )}
      </div>
    </div>
  );
};
