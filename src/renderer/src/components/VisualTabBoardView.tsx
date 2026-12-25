import React from 'react';
import { Columns2, Moon, Volume2, VolumeX, X } from 'lucide-react';
import type { Tab } from '@shared/types';
import { formatKB, getDisplayTabTitle, getHostname } from '../utils/format';
import { SiteFavicon } from './chrome/SiteFavicon';
import { SwitcherCardThumbnail } from './VisualTabGridCard';

export interface SwitcherBoardColumn {
  id: string;
  title: string;
  colorHex: string;
  tabs: Tab[];
}

export interface VisualTabBoardViewProps {
  boardColumns: SwitcherBoardColumn[];
  orderedBoardTabs: Tab[];
  boardTabIndexMap: Map<string, number>;
  boardCardRefs: React.RefObject<Map<string, HTMLButtonElement | null>>;
  activeTabId: string | null;
  selectedIdx: number;
  onSelectIdx: (idx: number) => void;
  onActivateTab: (tabId: string, workspaceId: string) => void;
  onToggleMute: (tabId: string) => void;
  onToggleHibernate: (tab: Tab) => void;
  onOpenSplit: (tabId: string) => void;
  onCloseTab: (tabId: string) => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export const VisualTabBoardView: React.FC<VisualTabBoardViewProps> = ({
  boardColumns,
  orderedBoardTabs,
  boardTabIndexMap,
  boardCardRefs,
  activeTabId,
  selectedIdx,
  onSelectIdx,
  onActivateTab,
  onToggleMute,
  onToggleHibernate,
  onOpenSplit,
  onCloseTab,
  t,
}) => (
  <div
    id="aether-switcher-tabpanel-board"
    role="tabpanel"
    aria-labelledby="aether-switcher-tab-board"
    className="flex-1 overflow-y-auto p-4 grid grid-cols-1 lg:grid-cols-3 gap-4 items-stretch"
  >
    {boardColumns.length === 0 ? (
      <div className="col-span-full py-12 text-center text-body text-chrome-muted">
        {t('switcher.noMatches')}
      </div>
    ) : (
      boardColumns.map((col) => {
        const featuredTab = col.tabs.find((item) => item.id === activeTabId) ?? col.tabs[0];
        const compactTabs = col.tabs.filter((item) => item.id !== featuredTab?.id);
        if (!featuredTab) return null;
        const featuredTitle = getDisplayTabTitle(featuredTab, t);
        const featuredHost = getHostname(featuredTab.url);
        const featuredMemory = featuredTab.isHibernated
          ? t('tabs.hibernated')
          : featuredTab.memoryKB > 0
            ? formatKB(featuredTab.memoryKB)
            : null;
        const selectedBoardTabId =
          orderedBoardTabs[selectedIdx]?.id ?? activeTabId ?? orderedBoardTabs[0]?.id ?? null;
        const featuredSelected = featuredTab.id === selectedBoardTabId;
        const featuredBoardIdx = boardTabIndexMap.get(featuredTab.id) ?? 0;

        return (
          <article
            key={col.id}
            className="rounded-ae-xl bg-tonal-surface p-4 flex flex-col gap-3 border border-chrome"
          >
            <header className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 min-w-0">
                <span
                  className="w-2.5 h-2.5 rounded-full shrink-0"
                  style={{ backgroundColor: col.colorHex }}
                />
                <h3 className="text-body font-semibold text-chrome truncate">{col.title}</h3>
              </div>
              <span className="font-mono text-micro tabular-nums px-2 py-0.5 rounded-ae-xs bg-[var(--aether-tonal-surface-lowest)] text-chrome-muted shrink-0">
                {t('tabsBoard.tabCount', { count: String(col.tabs.length) })}
              </span>
            </header>

            <div
              className={`rounded-ae-lg bg-tonal-surface-lowest p-3 border shadow-ae-bento transition-colors duration-ae-micro ease-ae-out space-y-2 ${
                featuredSelected ? 'border-accent' : 'border-chrome hover:border-chrome-strong'
              }`}
            >
              <button
                ref={(el) => {
                  if (el) {
                    boardCardRefs.current.set(featuredTab.id, el);
                  } else {
                    boardCardRefs.current.delete(featuredTab.id);
                  }
                }}
                type="button"
                tabIndex={featuredSelected ? 0 : -1}
                onFocus={() => onSelectIdx(featuredBoardIdx)}
                onClick={() => onActivateTab(featuredTab.id, featuredTab.workspaceId)}
                className="w-full text-start focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent rounded-ae-md space-y-2"
              >
                <SwitcherCardThumbnail
                  thumbnailUrl={featuredTab.thumbnailUrl}
                  title={featuredTitle}
                />
                <div className="flex items-start justify-between gap-2">
                  <div className="flex items-center gap-2 min-w-0">
                    <SiteFavicon
                      url={featuredTab.url}
                      title={featuredTitle}
                      src={featuredTab.favicon}
                      size="md"
                      framed
                    />
                    <div className="min-w-0">
                      <div className="text-caption font-semibold text-chrome truncate">
                        {featuredTitle}
                      </div>
                      <div className="font-mono text-micro text-chrome-muted truncate">
                        {featuredHost || featuredTab.url}
                      </div>
                    </div>
                  </div>
                  <span
                    className={`px-1.5 py-0.5 rounded-ae-xs text-micro font-semibold shrink-0 ${
                      featuredTab.id === activeTabId
                        ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                        : 'bg-[var(--aether-tonal-surface)] text-chrome-muted'
                    }`}
                  >
                    {featuredTab.isHibernated
                      ? t('tabsBoard.sleepingLabel')
                      : featuredTab.isPinned
                        ? t('tabsBoard.pinnedLabel')
                        : t('tabsBoard.activeLabel')}
                  </span>
                </div>
              </button>

              <div className="flex items-center justify-between pt-1.5 border-t border-chrome text-micro text-chrome-muted">
                <span className="font-mono tabular-nums">{featuredMemory ?? ''}</span>
                <div className="flex items-center gap-0.5">
                  <button
                    type="button"
                    aria-label={featuredTab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
                    title={featuredTab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
                    onClick={() => onToggleMute(featuredTab.id)}
                    className="w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-ae-xs hover:bg-chrome-surface text-chrome-muted hover:text-chrome"
                  >
                    {featuredTab.isMuted ? (
                      <VolumeX className="w-3 h-3 text-[var(--aether-danger-fg)]" />
                    ) : (
                      <Volume2 className="w-3 h-3" />
                    )}
                  </button>
                  <button
                    type="button"
                    aria-label={featuredTab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
                    title={featuredTab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
                    onClick={() => onToggleHibernate(featuredTab)}
                    className="w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-ae-xs hover:bg-chrome-surface text-[var(--aether-warning-fg)]"
                  >
                    <Moon className="w-3 h-3" />
                  </button>
                  <button
                    type="button"
                    aria-label={t('tabs.openSplit')}
                    title={t('tabs.openSplit')}
                    onClick={() => onOpenSplit(featuredTab.id)}
                    className="w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-ae-xs hover:bg-chrome-surface text-accent"
                  >
                    <Columns2 className="w-3 h-3" />
                  </button>
                  {!featuredTab.isPinned && (
                    <button
                      type="button"
                      aria-label={t('tabs.closeTab')}
                      title={t('tabs.closeTab')}
                      onClick={() => onCloseTab(featuredTab.id)}
                      className="w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-ae-xs hover:bg-status-danger-bg text-status-danger-fg"
                    >
                      <X className="w-3 h-3" />
                    </button>
                  )}
                </div>
              </div>
            </div>

            {compactTabs.length > 0 && (
              <div className="flex flex-col gap-1.5">
                {compactTabs.map((tab) => {
                  const displayTitle = getDisplayTabTitle(tab, t);
                  const host = getHostname(tab.url);
                  const compactMemory = tab.isHibernated
                    ? t('tabsBoard.sleepingLabel')
                    : tab.memoryKB > 0
                      ? formatKB(tab.memoryKB)
                      : null;
                  const rowSelected = tab.id === selectedBoardTabId;
                  return (
                    <div
                      key={tab.id}
                      className={`flex items-center justify-between gap-2 rounded-ae-lg bg-tonal-surface-lowest px-2.5 py-2 border transition-colors duration-ae-micro ease-ae-out ${
                        rowSelected ? 'border-accent' : 'border-chrome hover:border-chrome-strong'
                      } ${tab.isHibernated ? 'opacity-75' : ''}`}
                    >
                      <button
                        ref={(el) => {
                          if (el) {
                            boardCardRefs.current.set(tab.id, el);
                          } else {
                            boardCardRefs.current.delete(tab.id);
                          }
                        }}
                        type="button"
                        tabIndex={rowSelected ? 0 : -1}
                        onFocus={() => onSelectIdx(boardTabIndexMap.get(tab.id) ?? 0)}
                        onClick={() => onActivateTab(tab.id, tab.workspaceId)}
                        className="flex items-center gap-2 min-w-0 flex-1 text-start focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent rounded-ae-sm"
                      >
                        <SiteFavicon
                          url={tab.url}
                          title={displayTitle}
                          src={tab.favicon}
                          size="md"
                          framed
                        />
                        <div className="min-w-0">
                          <div className="text-caption font-medium text-chrome truncate">
                            {displayTitle}
                          </div>
                          <div className="font-mono text-micro text-chrome-muted truncate">
                            {host || tab.url}
                            {compactMemory ? ` · ${compactMemory}` : ''}
                          </div>
                        </div>
                      </button>
                      {!tab.isPinned && (
                        <button
                          type="button"
                          aria-label={t('tabs.closeTab')}
                          onClick={() => onCloseTab(tab.id)}
                          className="w-6 h-6 rounded-ae-sm inline-flex items-center justify-center text-chrome-muted hover:text-status-danger-fg hover:bg-status-danger-bg shrink-0"
                        >
                          <X className="w-3.5 h-3.5" />
                        </button>
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </article>
        );
      })
    )}
  </div>
);
