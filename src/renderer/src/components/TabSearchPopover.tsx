import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Globe, Moon, RotateCcw, Search, Sun, Volume2, VolumeX, X } from 'lucide-react';
import { AetherMonogram } from './chrome/AetherMonogram';
import type { ClosedTabEntry } from '@shared/types';
import { useApi, useOverlayCore, useTabsCore, useToast } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { formatRelativeTime, fuzzyMatch, isInternalUrl } from '../utils/format';
import { AnchoredPopover } from './AnchoredPopover';
import { SiteFavicon } from './chrome/SiteFavicon';
import { ariaLabelButtonSelector, usePopoverAnchorRect } from './popovers/usePopoverAnchor';
import { getLocalizedWorkspaceName } from './TabItem';

const TabSearchFavicon: React.FC<{
  src?: string;
  url: string;
  fallback: React.ReactNode;
}> = ({ src, url, fallback }) => {
  if (isInternalUrl(url)) {
    return <AetherMonogram size={14} className="text-accent shrink-0" />;
  }
  return (
    <SiteFavicon
      src={src}
      className="w-3.5 h-3.5 rounded-sm object-contain shrink-0"
      fallback={fallback}
    />
  );
};

export const TabSearchPopover: React.FC = () => {
  const api = useApi();
  const { tabs, activeTab, activeTabId, workspaces, activeWorkspace, activeWorkspaceId } = useTabsCore();
  const { activePopover, setActivePopover } = useOverlayCore();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [query, setQuery] = useState('');
  const [closedTabs, setClosedTabs] = useState<ClosedTabEntry[]>([]);
  const [selectedIdx, setSelectedIdx] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const itemRefs = useRef<(HTMLElement | null)[]>([]);

  const isOpen = activePopover === 'tab-search';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    '[data-tab-search-trigger="true"]',
    ariaLabelButtonSelector(t('tabs.searchTabs')),
    ariaLabelButtonSelector(t('toolbar.moreTools')),
    ariaLabelButtonSelector(t('controlCenter.title')),
  ]);

  useEffect(() => {
    if (!isOpen) {
      setQuery('');
      setSelectedIdx(0);
      return;
    }
    setSelectedIdx(0);
    api.tabs
      .getClosed()
      .then(setClosedTabs)
      .catch(() => setClosedTabs([]));
  }, [isOpen, api]);

  const workspaceMap = useMemo(() => {
    const m = new Map<string, (typeof workspaces)[number]>();
    workspaces.forEach((w) => m.set(w.id, w));
    return m;
  }, [workspaces]);

  const wsMap = useMemo(() => {
    const m = new Map<string, string>();
    workspaces.forEach((w) => m.set(w.id, getLocalizedWorkspaceName(w, t)));
    return m;
  }, [workspaces, t]);

  const isStrictContext = Boolean(
    activeWorkspace?.strictIsolation || activeWorkspace?.isPrivate || activeTab?.isPrivate
  );

  const isolatedTabs = useMemo(() => {
    return tabs.filter((tab) => {
      if (tab.isPrivate && !isStrictContext && tab.workspaceId !== activeWorkspaceId) return false;
      if (isStrictContext && tab.workspaceId !== activeWorkspaceId) return false;
      const tabWs = workspaceMap.get(tab.workspaceId);
      if ((tabWs?.strictIsolation || tabWs?.isPrivate) && tab.workspaceId !== activeWorkspaceId) {
        return false;
      }
      return true;
    });
  }, [tabs, workspaceMap, isStrictContext, activeWorkspaceId]);

  const filteredOpen = useMemo(() => {
    const q = query.trim();
    if (!q) return isolatedTabs;
    return isolatedTabs
      .map((tab) => ({
        tab,
        score: Math.max(fuzzyMatch(q, tab.title), fuzzyMatch(q, tab.url)),
      }))
      .filter((x) => x.score > 0)
      .sort((a, b) => b.score - a.score)
      .map((x) => x.tab);
  }, [isolatedTabs, query]);

  const filteredClosed = useMemo(() => {
    const isolatedClosed = closedTabs.filter((c) => {
      if (activeWorkspace?.isPrivate || activeTab?.isPrivate) return false;
      if (isStrictContext && c.workspaceId !== activeWorkspaceId) return false;
      const cWs = workspaceMap.get(c.workspaceId);
      if ((cWs?.strictIsolation || cWs?.isPrivate) && c.workspaceId !== activeWorkspaceId) {
        return false;
      }
      return true;
    });
    const q = query.trim();
    if (!q) return isolatedClosed.slice(0, 12);
    return isolatedClosed
      .filter((c) => fuzzyMatch(q, c.title) > 0 || fuzzyMatch(q, c.url) > 0)
      .slice(0, 12);
  }, [closedTabs, query, activeWorkspace?.isPrivate, activeTab?.isPrivate, isStrictContext, activeWorkspaceId, workspaceMap]);

  const totalCount = filteredOpen.length + filteredClosed.length;

  useEffect(() => {
    setSelectedIdx(0);
  }, [query]);

  useEffect(() => {
    if (selectedIdx >= totalCount && totalCount > 0) {
      setSelectedIdx(totalCount - 1);
    }
  }, [totalCount, selectedIdx]);

  useEffect(() => {
    if (!isOpen) return;
    itemRefs.current[selectedIdx]?.scrollIntoView({ block: 'nearest' });
  }, [isOpen, selectedIdx]);

  const activateSelected = async (idx: number) => {
    if (idx < filteredOpen.length) {
      const openTab = filteredOpen[idx];
      if (!openTab) return;
      setActivePopover('none');
      try {
        if (openTab.workspaceId && openTab.workspaceId !== activeWorkspaceId) {
          await api.workspaces.switch(openTab.workspaceId);
        }
        await api.tabs.activate(openTab.id);
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
      return;
    }
    const closedEntry = filteredClosed[idx - filteredOpen.length];
    if (!closedEntry) return;
    setActivePopover('none');
    try {
      await api.tabs.create({ url: closedEntry.url, activate: true });
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleOptionKeyDown = (e: React.KeyboardEvent<HTMLButtonElement>, idx: number) => {
    if (e.nativeEvent.isComposing || e.keyCode === 229) return;
    if (e.key === 'ArrowDown' && totalCount > 0) {
      e.preventDefault();
      const next = (idx + 1) % totalCount;
      setSelectedIdx(next);
      itemRefs.current[next]?.focus();
    } else if (e.key === 'ArrowUp' && totalCount > 0) {
      e.preventDefault();
      const next = (idx - 1 + totalCount) % totalCount;
      setSelectedIdx(next);
      itemRefs.current[next]?.focus();
    }
  };

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => setActivePopover('none')}
      ariaLabel={t('tabs.searchTabs')}
      anchorRect={anchorRect}
      align="end"
      fallbackTop={46}
      fallbackRight={48}
      widthClassName="w-96 max-w-[calc(100vw-16px)]"
      bodyClassName="flex flex-col flex-1 min-h-0 overflow-hidden"
      initialFocusRef={inputRef}
      closeLabel={t('common.close')}
    >
      <div className="flex flex-col flex-1 min-h-0">
        {/* Search Input */}
        <div className="flex items-center gap-2 px-3 h-11 bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border-b border-[var(--aether-border)]/60 shrink-0">
          <Search className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
          <input
            ref={inputRef}
            role="combobox"
            aria-autocomplete="list"
            aria-expanded={totalCount > 0}
            aria-controls="aether-tabsearch-listbox"
            aria-activedescendant={totalCount > 0 ? `aether-tabsearch-opt-${selectedIdx}` : undefined}
            aria-label={t('tabs.searchTabs')}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing || e.keyCode === 229) return;
              if (e.key === 'ArrowDown') {
                e.preventDefault();
                if (totalCount > 0) {
                  setSelectedIdx((i) => (i + 1) % totalCount);
                }
              } else if (e.key === 'ArrowUp') {
                e.preventDefault();
                if (totalCount > 0) {
                  setSelectedIdx((i) => (i - 1 + totalCount) % totalCount);
                }
              } else if (e.key === 'Enter' && totalCount > 0) {
                e.preventDefault();
                void activateSelected(selectedIdx);
              }
            }}
            placeholder={`${t('tabs.searchTabs')} (Ctrl+Shift+A)...`}
            className="flex-1 bg-transparent text-[13px] text-chrome outline-none placeholder:text-chrome-muted"
          />
          <button
            type="button"
            aria-label={t('common.close')}
            onClick={() => setActivePopover('none')}
            className="p-1 rounded hover:bg-chrome-hover text-chrome-muted"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>

        <div
          id="aether-tabsearch-listbox"
          role="listbox"
          aria-label={t('tabs.searchTabs')}
          className="flex-1 overflow-y-auto p-2 space-y-3"
        >
          {/* Open Tabs */}
          <div role="group" aria-label={t('tabs.openTabs')} className="space-y-1">
            <div role="presentation" className="px-2 text-[10px] font-semibold uppercase tracking-wider text-chrome-muted">
              {t('tabs.openTabs')} ({filteredOpen.length})
            </div>
            {filteredOpen.length === 0 ? (
              <div role="presentation" className="px-2 py-3 text-[12px] text-chrome-muted">
                {t('tabs.noMatchingTabs')}
              </div>
            ) : (
              filteredOpen.map((tab, idx) => {
                const isSelected = idx === selectedIdx;
                const isActive = tab.id === activeTabId;
                return (
                  <div
                    key={tab.id}
                    onMouseEnter={() => setSelectedIdx(idx)}
                    className={`group flex items-center gap-1 px-2.5 py-2 rounded-[12px] transition-colors ${
                      isSelected
                        ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] ring-1 ring-[var(--aether-tonal-indigo)]/45'
                        : isActive
                          ? 'bg-[var(--aether-tonal-surface)]/80'
                          : 'hover:bg-[var(--aether-tonal-surface)]'
                    }`}
                  >
                    <button
                      id={`aether-tabsearch-opt-${idx}`}
                      ref={(el) => {
                        itemRefs.current[idx] = el;
                      }}
                      type="button"
                      role="option"
                      aria-selected={isSelected}
                      tabIndex={isSelected ? 0 : -1}
                      onFocus={() => setSelectedIdx(idx)}
                      onClick={() => void activateSelected(idx)}
                      onKeyDown={(e) => handleOptionKeyDown(e, idx)}
                      className="flex-1 flex items-center gap-2 min-w-0 text-left cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent rounded-lg"
                    >
                      {tab.isHibernated ? (
                        <Moon className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0" />
                      ) : (
                        <TabSearchFavicon
                          src={tab.favicon}
                          url={tab.url}
                          fallback={<Globe className="w-3.5 h-3.5 text-accent shrink-0" />}
                        />
                      )}
                      <span className="flex-1 min-w-0">
                        <span className="block text-[12px] font-medium truncate">
                          {tab.title || tab.url}
                        </span>
                        <span className="text-[10px] text-chrome-muted truncate flex items-center gap-1.5">
                          <span>{wsMap.get(tab.workspaceId) || t('containers.personal')}</span>
                          <span>•</span>
                          <span className="truncate">{tab.url}</span>
                        </span>
                      </span>
                    </button>
                    <div className="flex items-center gap-0.5 shrink-0">
                      <button
                        type="button"
                        aria-label={tab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
                        title={tab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
                        onClick={(e) => {
                          e.stopPropagation();
                          void api.tabs.toggleMute(tab.id).catch(() =>
                            showToast(t('common.actionFailed'), 'error')
                          );
                        }}
                        className={`p-1 rounded hover:bg-chrome-bg shrink-0 transition-opacity ${
                          tab.isAudible || tab.isMuted
                            ? 'opacity-100'
                            : 'opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus-visible:opacity-100'
                        } ${
                          tab.isMuted
                            ? 'text-[var(--aether-danger-fg)]'
                            : tab.isAudible
                              ? 'text-[var(--aether-success-fg)]'
                              : 'text-chrome-muted hover:text-chrome'
                        }`}
                      >
                        {tab.isMuted ? (
                          <VolumeX className="w-3.5 h-3.5" />
                        ) : (
                          <Volume2 className="w-3.5 h-3.5" />
                        )}
                      </button>
                      <button
                        type="button"
                        aria-label={tab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
                        title={tab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
                        onClick={(e) => {
                          e.stopPropagation();
                          const op = tab.isHibernated
                            ? api.tabs.wake(tab.id)
                            : api.tabs.hibernate(tab.id);
                          void op.catch(() => showToast(t('common.actionFailed'), 'error'));
                        }}
                        className={`p-1 rounded hover:bg-chrome-bg shrink-0 transition-opacity ${
                          tab.isHibernated
                            ? 'opacity-100 text-[var(--aether-warning-fg)]'
                            : 'opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus-visible:opacity-100 text-chrome-muted hover:text-chrome'
                        }`}
                      >
                        {tab.isHibernated ? (
                          <Sun className="w-3.5 h-3.5" />
                        ) : (
                          <Moon className="w-3.5 h-3.5" />
                        )}
                      </button>
                      {!tab.isPinned && (
                        <button
                          type="button"
                          aria-label={t('tabs.closeTab')}
                          title={t('tabs.closeTab')}
                          onClick={(e) => {
                            e.stopPropagation();
                            void api.tabs.close(tab.id).catch(() =>
                              showToast(t('common.actionFailed'), 'error')
                            );
                          }}
                          className="p-1 rounded opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus-visible:opacity-100 hover:bg-chrome-bg text-chrome-muted hover:text-chrome shrink-0"
                        >
                          <X className="w-3 h-3" />
                        </button>
                      )}
                    </div>
                  </div>
                );
              })
            )}
          </div>

          {/* Recently Closed Tabs */}
          <div role="group" aria-label={t('tabs.recentlyClosed')} className="space-y-1 pt-2 border-t border-[var(--aether-border)]/60">
            <div role="presentation" className="px-2 text-[10px] font-semibold uppercase tracking-wider text-chrome-muted">
              {t('tabs.recentlyClosed')} ({filteredClosed.length})
            </div>
            {filteredClosed.length === 0 ? (
              <div role="presentation" className="px-2 py-2 text-[12px] text-chrome-muted">
                {t('tabs.noClosedTabs')}
              </div>
            ) : (
              filteredClosed.map((entry, i) => {
                const flatIdx = filteredOpen.length + i;
                const isSelected = flatIdx === selectedIdx;
                return (
                  <button
                    key={`${entry.url}-${entry.closedAt}-${i}`}
                    id={`aether-tabsearch-opt-${flatIdx}`}
                    ref={(el) => {
                      itemRefs.current[flatIdx] = el;
                    }}
                    type="button"
                    role="option"
                    aria-selected={isSelected}
                    tabIndex={isSelected ? 0 : -1}
                    onFocus={() => setSelectedIdx(flatIdx)}
                    onMouseEnter={() => setSelectedIdx(flatIdx)}
                    onClick={() => void activateSelected(flatIdx)}
                    onKeyDown={(e) => handleOptionKeyDown(e, flatIdx)}
                    className={`w-full flex items-center gap-2 px-2.5 py-2 rounded-[12px] text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent ${
                      isSelected
                        ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] ring-1 ring-[var(--aether-tonal-indigo)]/45'
                        : 'hover:bg-[var(--aether-tonal-surface)]'
                    }`}
                  >
                    <TabSearchFavicon
                      src={entry.favicon}
                      url={entry.url}
                      fallback={<RotateCcw className="w-3.5 h-3.5 text-chrome-muted shrink-0" />}
                    />
                    <div className="flex-1 min-w-0">
                      <div className="text-[12px] font-medium truncate">{entry.title || entry.url}</div>
                      <div className="text-[10px] text-chrome-muted truncate">
                        {formatRelativeTime(entry.closedAt, {
                          justNow: t('time.justNow'),
                          minutesAgo: (count) => t('time.minutesAgo', { count }),
                          hoursAgo: (count) => t('time.hoursAgo', { count }),
                        })}{' '}
                        • {entry.url}
                      </div>
                    </div>
                  </button>
                );
              })
            )}
          </div>
        </div>
      </div>
    </AnchoredPopover>
  );
};
