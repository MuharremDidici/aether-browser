import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Globe, Moon, RotateCcw, Search, Volume2, X } from 'lucide-react';
import type { ClosedTabEntry } from '@shared/types';
import { useOverlay, useSettings, useTabs } from '../store/useBrowserStore';
import { aetherExtras } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { formatRelativeTime, fuzzyMatch } from '../utils/format';

export const TabSearchPopover: React.FC = () => {
  const { api } = useSettings();
  const { tabs, activeTabId, workspaces } = useTabs();
  const { activePopover, setActivePopover } = useOverlay();
  const { t } = useI18n();
  const [query, setQuery] = useState('');
  const [closedTabs, setClosedTabs] = useState<ClosedTabEntry[]>([]);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (activePopover !== 'tab-search') {
      setQuery('');
      return;
    }
    inputRef.current?.focus();
    aetherExtras
      .getClosedTabs()
      .then(setClosedTabs)
      .catch(() => setClosedTabs([]));
  }, [activePopover]);

  const wsMap = useMemo(() => {
    const m = new Map<string, string>();
    workspaces.forEach((w) => m.set(w.id, w.name));
    return m;
  }, [workspaces]);

  const filteredOpen = useMemo(() => {
    const q = query.trim();
    if (!q) return tabs;
    return tabs
      .map((tab) => ({
        tab,
        score: Math.max(fuzzyMatch(q, tab.title), fuzzyMatch(q, tab.url)),
      }))
      .filter((x) => x.score > 0)
      .sort((a, b) => b.score - a.score)
      .map((x) => x.tab);
  }, [tabs, query]);

  const filteredClosed = useMemo(() => {
    const q = query.trim();
    if (!q) return closedTabs.slice(0, 12);
    return closedTabs
      .filter((c) => fuzzyMatch(q, c.title) > 0 || fuzzyMatch(q, c.url) > 0)
      .slice(0, 12);
  }, [closedTabs, query]);

  if (activePopover !== 'tab-search') return null;

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover fixed top-11 right-28 w-96 max-w-[calc(100vw-24px)] rounded-2xl bg-chrome-surface border border-chrome overflow-hidden flex flex-col max-h-[75vh]"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Search Input */}
        <div className="flex items-center gap-2 px-3 h-10 border-b border-chrome shrink-0">
          <Search className="w-4 h-4 text-accent shrink-0" />
          <input
            ref={inputRef}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Escape') {
                e.preventDefault();
                setActivePopover('none');
              } else if (e.key === 'Enter' && filteredOpen[0]) {
                e.preventDefault();
                api.tabs.activate(filteredOpen[0].id);
                setActivePopover('none');
              }
            }}
            placeholder={`${t('tabs.searchTabs')} (Ctrl+Shift+A)...`}
            className="flex-1 bg-transparent text-[13px] text-chrome outline-none placeholder:text-chrome-muted"
          />
          <button
            type="button"
            onClick={() => setActivePopover('none')}
            className="p-1 rounded hover:bg-chrome-hover text-chrome-muted"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto p-2 space-y-3">
          {/* Open Tabs */}
          <div className="space-y-1">
            <div className="px-2 text-[10px] font-semibold uppercase tracking-wider text-chrome-muted">
              {t('tabs.openTabs')} ({filteredOpen.length})
            </div>
            {filteredOpen.length === 0 ? (
              <div className="px-2 py-3 text-[12px] text-chrome-muted">
                {t('tabs.noMatchingTabs')}
              </div>
            ) : (
              filteredOpen.map((tab) => (
                <div
                  key={tab.id}
                  onClick={() => {
                    api.tabs.activate(tab.id);
                    setActivePopover('none');
                  }}
                  className={`group flex items-center gap-2 px-2.5 py-2 rounded-xl cursor-pointer ${
                    tab.id === activeTabId ? 'bg-accent-soft' : 'hover:bg-chrome-hover'
                  }`}
                >
                  {tab.isHibernated ? (
                    <Moon className="w-3.5 h-3.5 text-amber-400 shrink-0" />
                  ) : (
                    <Globe className="w-3.5 h-3.5 text-accent shrink-0" />
                  )}
                  <div className="flex-1 min-w-0">
                    <div className="text-[12px] font-medium truncate">{tab.title || tab.url}</div>
                    <div className="text-[10px] text-chrome-muted truncate flex items-center gap-1.5">
                      <span>{wsMap.get(tab.workspaceId) || 'Personal'}</span>
                      <span>•</span>
                      <span className="truncate">{tab.url}</span>
                    </div>
                  </div>
                  {tab.isAudible && <Volume2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />}
                  {!tab.isPinned && (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        api.tabs.close(tab.id);
                      }}
                      className="p-1 rounded opacity-0 group-hover:opacity-100 hover:bg-chrome-bg text-chrome-muted hover:text-chrome shrink-0"
                    >
                      <X className="w-3 h-3" />
                    </button>
                  )}
                </div>
              ))
            )}
          </div>

          {/* Recently Closed Tabs */}
          <div className="space-y-1 pt-2 border-t border-chrome">
            <div className="px-2 text-[10px] font-semibold uppercase tracking-wider text-chrome-muted">
              {t('tabs.recentlyClosed')} ({filteredClosed.length})
            </div>
            {filteredClosed.length === 0 ? (
              <div className="px-2 py-2 text-[12px] text-chrome-muted">
                {t('tabs.noClosedTabs')}
              </div>
            ) : (
              filteredClosed.map((entry, i) => (
                <button
                  key={`${entry.url}-${entry.closedAt}-${i}`}
                  type="button"
                  onClick={() => {
                    api.tabs.create({ url: entry.url, activate: true });
                    setActivePopover('none');
                  }}
                  className="w-full flex items-center gap-2 px-2.5 py-2 rounded-xl hover:bg-chrome-hover text-left"
                >
                  <RotateCcw className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
                  <div className="flex-1 min-w-0">
                    <div className="text-[12px] font-medium truncate">{entry.title || entry.url}</div>
                    <div className="text-[10px] text-chrome-muted truncate">
                      {formatRelativeTime(entry.closedAt)} • {entry.url}
                    </div>
                  </div>
                </button>
              ))
            )}
          </div>
        </div>
      </div>
    </div>
  );
};
