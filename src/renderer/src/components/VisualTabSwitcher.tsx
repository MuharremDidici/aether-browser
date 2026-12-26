import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { FloatingLayerPortal } from './FloatingLayerPortal';
import type { Tab, TabGroupColor } from '@shared/types';
import {
  useActiveTab,
  useApi,
  useModalOverlayState,
  useOverlayActions,
  useTabsList,
  useToast,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { useLatestRef } from '../hooks/useLatestRef';
import { useModalInert } from '../hooks/useModalInert';
import { fuzzyMatch, getDisplayTabTitle, getHostname, isInternalUrl } from '../utils/format';
import { fireAndForgetIpc } from '../utils/ipcHelpers';
import { DEFAULT_FALLBACK_COLOR, SHARED_DIAL_COLORS, getGroupColorHex } from '../utils/theme';
import { getLocalizedWorkspaceName } from './TabItem';
import { VisualTabBoardView } from './VisualTabBoardView';
import { VisualTabGridCard } from './VisualTabGridCard';
import {
  VisualTabSwitcherFilters,
  VisualTabSwitcherHeader,
} from './VisualTabSwitcherChrome';

const AUTO_GROUP_PALETTE: TabGroupColor[] = [
  'cyan',
  'indigo',
  'amber',
  'emerald',
  'rose',
  'violet',
  'orange',
];

function isDocumentRtl(): boolean {
  return typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
}

export const VisualTabSwitcher: React.FC = () => {
  const api = useApi();
  const { tabs, tabGroups, activeWorkspaceId, workspaces } = useTabsList();
  const { activeTabId } = useActiveTab();
  const { visualSwitcherOpen } = useModalOverlayState();
  const { setVisualSwitcherOpen } = useOverlayActions();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [selectedIdx, setSelectedIdx] = useState(0);
  const [filterQuery, setFilterQuery] = useState('');
  const [scopeFilter, setScopeFilter] = useState<string>('all');
  const [viewMode, setViewMode] = useState<'board' | 'grid'>('board');
  const [groupingBusy, setGroupingBusy] = useState(false);
  const dialogRef = useRef<HTMLDivElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const viewTablistRef = useRef<HTMLDivElement>(null);
  const gridRef = useRef<HTMLDivElement>(null);
  const cardRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const boardCardRefs = useRef<Map<string, HTMLButtonElement | null>>(new Map());
  const activeTabIdRef = useLatestRef(activeTabId);

  const filteredTabs = useMemo(() => {
    let base = tabs;
    if (scopeFilter === 'audible') {
      base = base.filter((tab) => tab.isAudible || tab.isMuted);
    } else if (scopeFilter === 'sleeping') {
      base = base.filter((tab) => tab.isHibernated || tab.isSuspended);
    } else if (scopeFilter !== 'all') {
      base = base.filter((tab) => tab.workspaceId === scopeFilter);
    }
    const q = filterQuery.trim();
    if (!q) return base;
    return base
      .map((tab) => {
        const displayTitle = getDisplayTabTitle(tab, t);
        return {
          tab,
          score: Math.max(
            fuzzyMatch(q, displayTitle),
            fuzzyMatch(q, tab.title || ''),
            fuzzyMatch(q, tab.url) * 0.8
          ),
        };
      })
      .filter((x) => x.score > 0)
      .sort((a, b) => b.score - a.score)
      .map((x) => x.tab);
  }, [tabs, scopeFilter, filterQuery, t]);

  const filteredTabsRef = useLatestRef(filteredTabs);
  const viewModeRef = useLatestRef(viewMode);
  const selectedIdxRef = useLatestRef(selectedIdx);

  const sleepingCount = useMemo(
    () => filteredTabs.filter((tab) => tab.isHibernated || tab.isSuspended).length,
    [filteredTabs]
  );

  const boardColumns = useMemo(() => {
    const groupMap = new Map(tabGroups.map((g) => [g.id, g]));
    const cols: Array<{ id: string; title: string; colorHex: string; tabs: Tab[] }> = [];
    const groupedBuckets = new Map<string, Tab[]>();
    const ungrouped: Tab[] = [];

    for (const tab of filteredTabs) {
      if (tab.groupId && groupMap.has(tab.groupId)) {
        const list = groupedBuckets.get(tab.groupId) ?? [];
        list.push(tab);
        groupedBuckets.set(tab.groupId, list);
      } else {
        ungrouped.push(tab);
      }
    }

    for (const [groupId, list] of groupedBuckets.entries()) {
      const grp = groupMap.get(groupId);
      if (!grp || list.length === 0) continue;
      cols.push({
        id: `grp-${grp.id}`,
        title: grp.name,
        colorHex: getGroupColorHex(grp.color),
        tabs: list,
      });
    }

    if (ungrouped.length > 0) {
      const byWorkspace = new Map<string, Tab[]>();
      for (const tab of ungrouped) {
        const key = tab.workspaceId || 'default';
        const list = byWorkspace.get(key) ?? [];
        list.push(tab);
        byWorkspace.set(key, list);
      }
      if (byWorkspace.size > 1) {
        for (const [wsId, list] of byWorkspace.entries()) {
          const ws = workspaces.find((w) => w.id === wsId);
          cols.push({
            id: `ws-${wsId}`,
            title: ws ? getLocalizedWorkspaceName(ws, t) : t('tabsBoard.ungrouped'),
            colorHex: ws ? getGroupColorHex(ws.color) : DEFAULT_FALLBACK_COLOR,
            tabs: list,
          });
        }
      } else {
        cols.push({
          id: 'ungrouped',
          title: t('tabsBoard.ungrouped'),
          colorHex: SHARED_DIAL_COLORS[5],
          tabs: ungrouped,
        });
      }
    }
    return cols;
  }, [filteredTabs, tabGroups, workspaces, t]);

  const { orderedBoardTabs, boardColumnTabs } = useMemo(() => {
    const out: Tab[] = [];
    const colTabs: Tab[][] = [];
    for (const col of boardColumns) {
      const featured = col.tabs.find((item) => item.id === activeTabId) ?? col.tabs[0];
      if (!featured) continue;
      const orderedCol: Tab[] = [featured];
      for (const item of col.tabs) {
        if (item.id !== featured.id) orderedCol.push(item);
      }
      colTabs.push(orderedCol);
      out.push(...orderedCol);
    }
    return { orderedBoardTabs: out, boardColumnTabs: colTabs };
  }, [boardColumns, activeTabId]);

  const boardTabIndexMap = useMemo(
    () => new Map(orderedBoardTabs.map((tab, idx) => [tab.id, idx])),
    [orderedBoardTabs]
  );

  const boardOrderRef = useLatestRef(orderedBoardTabs);
  const boardColumnTabsRef = useLatestRef(boardColumnTabs);
  const boardTabIndexMapRef = useLatestRef(boardTabIndexMap);

  const switchViewMode = useCallback(
    (nextMode: 'board' | 'grid') => {
      if (nextMode === viewModeRef.current) return;
      const prevList =
        viewModeRef.current === 'board' ? boardOrderRef.current : filteredTabsRef.current;
      const currentTabId = prevList[selectedIdxRef.current]?.id ?? activeTabIdRef.current;
      const nextList = nextMode === 'board' ? boardOrderRef.current : filteredTabsRef.current;
      const remappedIdx = currentTabId
        ? nextList.findIndex((tab) => tab.id === currentTabId)
        : -1;
      setViewMode(nextMode);
      setSelectedIdx(remappedIdx >= 0 ? remappedIdx : 0);
    },
    [viewModeRef, boardOrderRef, filteredTabsRef, selectedIdxRef, activeTabIdRef]
  );

  useFocusTrap(visualSwitcherOpen, dialogRef, {
    initialFocusRef: searchInputRef,
    onEscape: () => setVisualSwitcherOpen(false),
  });
  useModalInert(visualSwitcherOpen, dialogRef);

  const getGridCols = useCallback((): number => {
    if (gridRef.current) {
      const cols = getComputedStyle(gridRef.current)
        .gridTemplateColumns.split(' ')
        .filter((s) => s.trim().length > 0).length;
      if (cols > 0) return cols;
    }
    if (typeof window !== 'undefined') {
      if (window.innerWidth >= 768) return 3;
      if (window.innerWidth >= 640) return 2;
    }
    return 1;
  }, []);

  useLayoutEffect(() => {
    if (!visualSwitcherOpen || typeof window === 'undefined') return;
    window.dispatchEvent(new CustomEvent('aether:sync-cutouts-now'));
    return () => {
      window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
    };
  }, [visualSwitcherOpen]);

  useEffect(() => {
    cardRefs.current.length = filteredTabs.length;
  }, [filteredTabs.length]);

  useEffect(() => {
    if (!visualSwitcherOpen) {
      setFilterQuery('');
      setScopeFilter('all');
      boardCardRefs.current.clear();
      cardRefs.current.length = 0;
      return;
    }
    const activeList =
      viewModeRef.current === 'board' ? boardOrderRef.current : filteredTabsRef.current;
    const idx = Math.max(
      0,
      activeList.findIndex((tab) => tab.id === activeTabIdRef.current)
    );
    setSelectedIdx(idx);
    const raf = window.requestAnimationFrame(() => {
      searchInputRef.current?.focus();
    });
    return () => window.cancelAnimationFrame(raf);
  }, [visualSwitcherOpen, viewModeRef, boardOrderRef, filteredTabsRef, activeTabIdRef]);

  useEffect(() => {
    if (!visualSwitcherOpen || filteredTabs.length === 0) return;
    if (selectedIdx >= filteredTabs.length) {
      setSelectedIdx(filteredTabs.length - 1);
    }
  }, [visualSwitcherOpen, filteredTabs.length, selectedIdx]);

  useEffect(() => {
    if (!visualSwitcherOpen) return;
    if (viewMode === 'board') {
      const targetTab = boardOrderRef.current[selectedIdx];
      if (targetTab) {
        boardCardRefs.current.get(targetTab.id)?.scrollIntoView({ block: 'nearest' });
      }
      return;
    }
    cardRefs.current[selectedIdx]?.scrollIntoView({ block: 'nearest' });
  }, [visualSwitcherOpen, selectedIdx, viewMode, boardOrderRef]);

  const activateTabById = useCallback(
    async (tabId: string, workspaceId?: string) => {
      try {
        if (workspaceId && workspaceId !== activeWorkspaceId) {
          await api.workspaces.switch(workspaceId);
        }
        await api.tabs.activate(tabId);
        setVisualSwitcherOpen(false);
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [activeWorkspaceId, api, setVisualSwitcherOpen, showToast, t]
  );

  useEffect(() => {
    if (!visualSwitcherOpen) return;
    const moveSelection = (nextIdx: number, activeList: Tab[]) => {
      setSelectedIdx(nextIdx);
      if (document.activeElement !== searchInputRef.current) {
        if (viewModeRef.current === 'board') {
          const targetTab = activeList[nextIdx];
          if (targetTab) boardCardRefs.current.get(targetTab.id)?.focus();
        } else {
          cardRefs.current[nextIdx]?.focus();
        }
      }
    };
    const onKey = (e: KeyboardEvent) => {
      const inViewTablist = Boolean(
        viewTablistRef.current && viewTablistRef.current.contains(document.activeElement)
      );
      if (inViewTablist) return;
      const activeList =
        viewModeRef.current === 'board' ? boardOrderRef.current : filteredTabsRef.current;
      if (activeList.length === 0) return;
      const inSearchInput = document.activeElement === searchInputRef.current;
      if ((e.key === 'ArrowRight' || e.key === 'ArrowLeft') && !inSearchInput) {
        e.preventDefault();
        const visualDelta = e.key === 'ArrowRight' ? 1 : -1;
        const logicalDelta = isDocumentRtl() ? -visualDelta : visualDelta;
        if (viewModeRef.current === 'board') {
          const cols = boardColumnTabsRef.current;
          const currentTab = activeList[selectedIdx];
          if (cols.length > 1 && currentTab) {
            let curCol = -1;
            let curRow = 0;
            for (let c = 0; c < cols.length; c++) {
              const r = cols[c]!.findIndex((item) => item.id === currentTab.id);
              if (r !== -1) {
                curCol = c;
                curRow = r;
                break;
              }
            }
            if (curCol !== -1) {
              const nextColIdx = (curCol + logicalDelta + cols.length) % cols.length;
              const targetCol = cols[nextColIdx]!;
              const targetTab = targetCol[Math.min(curRow, targetCol.length - 1)];
              const targetIdx = targetTab
                ? boardTabIndexMapRef.current.get(targetTab.id)
                : undefined;
              if (targetIdx !== undefined) {
                moveSelection(targetIdx, activeList);
                return;
              }
            }
          }
        }
        moveSelection(
          (selectedIdx + logicalDelta + activeList.length) % activeList.length,
          activeList
        );
      } else if (e.key === 'ArrowDown') {
        e.preventDefault();
        const step = inSearchInput || viewModeRef.current === 'board' ? 1 : getGridCols();
        moveSelection(Math.min(activeList.length - 1, selectedIdx + step), activeList);
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        const step = inSearchInput || viewModeRef.current === 'board' ? 1 : getGridCols();
        moveSelection(Math.max(0, selectedIdx - step), activeList);
      } else if (e.key === 'Enter') {
        const target = activeList[selectedIdx];
        if (!target) return;
        const activeEl = document.activeElement;
        if (activeEl?.tagName === 'BUTTON' || activeEl?.getAttribute('role') === 'button') return;
        e.preventDefault();
        void activateTabById(target.id, target.workspaceId);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [
    visualSwitcherOpen,
    selectedIdx,
    activateTabById,
    getGridCols,
    viewModeRef,
    boardOrderRef,
    filteredTabsRef,
    boardColumnTabsRef,
    boardTabIndexMapRef,
  ]);

  const handleAutoGroup = useCallback(async () => {
    if (groupingBusy) return;
    setGroupingBusy(true);
    try {
      const candidateTabs = tabs.filter(
        (tab) =>
          tab.workspaceId === activeWorkspaceId &&
          !tab.isPinned &&
          !tab.groupId &&
          !isInternalUrl(tab.url)
      );
      const byDomain = new Map<string, Tab[]>();
      for (const tab of candidateTabs) {
        const host = getHostname(tab.url).replace(/^www\./, '');
        if (!host) continue;
        const list = byDomain.get(host) ?? [];
        list.push(tab);
        byDomain.set(host, list);
      }
      let created = 0;
      let colorIdx = 0;
      for (const [host, domainTabs] of byDomain.entries()) {
        if (domainTabs.length < 2) continue;
        const color = AUTO_GROUP_PALETTE[colorIdx % AUTO_GROUP_PALETTE.length] ?? 'cyan';
        colorIdx++;
        const grp = await api.groups.create(host, color, activeWorkspaceId);
        for (const tab of domainTabs) {
          await api.tabs.setGroup(tab.id, grp.id);
        }
        created++;
      }
      showToast(
        created > 0
          ? `${t('tabsBoard.autoGroup')}: ${created}`
          : t('switcher.autoGroupNone'),
        created > 0 ? 'success' : 'info'
      );
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setGroupingBusy(false);
    }
  }, [groupingBusy, tabs, activeWorkspaceId, api, showToast, t]);

  if (!visualSwitcherOpen) return null;

  const notifyFailed = () => showToast(t('common.actionFailed'), 'error');
  const handleToggleMute = (tabId: string) =>
    fireAndForgetIpc(api.tabs.toggleMute(tabId), {
      label: 'VisualTabSwitcher.toggleMute',
      notify: notifyFailed,
    });
  const handleToggleHibernate = (tab: Tab) =>
    fireAndForgetIpc(tab.isHibernated ? api.tabs.wake(tab.id) : api.tabs.hibernate(tab.id), {
      label: 'VisualTabSwitcher.toggleHibernate',
      notify: notifyFailed,
    });
  const handleCloseTab = (tabId: string) =>
    fireAndForgetIpc(api.tabs.close(tabId), {
      label: 'VisualTabSwitcher.closeTab',
      notify: notifyFailed,
    });
  const handleOpenSplit = (tabId: string) => {
    void (async () => {
      try {
        await api.splitView.enable(undefined, tabId);
        setVisualSwitcherOpen(false);
      } catch {
        notifyFailed();
      }
    })();
  };

  const modalNode = (
    <div
      className="fixed inset-0 z-modal flex items-center justify-center p-6"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) setVisualSwitcherOpen(false);
      }}
    >
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('switcher.title')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="aether-pop-in w-full max-w-[1080px] max-h-[82vh] flex flex-col rounded-ae-2xl bg-tonal-surface-low border border-chrome shadow-ae-modal overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <VisualTabSwitcherHeader
          totalTabs={filteredTabs.length}
          columnCount={boardColumns.length}
          sleepingCount={sleepingCount}
          filterQuery={filterQuery}
          viewMode={viewMode}
          groupingBusy={groupingBusy}
          searchInputRef={searchInputRef}
          viewTablistRef={viewTablistRef}
          onChangeFilterQuery={setFilterQuery}
          onSwitchViewMode={switchViewMode}
          onSleepIdle={() => {
            void (async () => {
              try {
                const count = await api.tabs.hibernateInactive();
                if (count > 0) {
                  showToast(`${count} ${t('tabs.hibernated')}`, 'success');
                } else {
                  showToast(t('tabs.noIdleTabsToSleep'), 'info');
                }
              } catch {
                notifyFailed();
              }
            })();
          }}
          onAutoGroup={() => void handleAutoGroup()}
          onClose={() => setVisualSwitcherOpen(false)}
          t={t}
        />

        <VisualTabSwitcherFilters
          tabs={tabs}
          workspaces={workspaces}
          scopeFilter={scopeFilter}
          onSelectScope={setScopeFilter}
          t={t}
        />

        {viewMode === 'board' ? (
          <VisualTabBoardView
            boardColumns={boardColumns}
            orderedBoardTabs={orderedBoardTabs}
            boardTabIndexMap={boardTabIndexMap}
            boardCardRefs={boardCardRefs}
            activeTabId={activeTabId}
            selectedIdx={selectedIdx}
            onSelectIdx={setSelectedIdx}
            onActivateTab={(tabId, wsId) => void activateTabById(tabId, wsId)}
            onToggleMute={handleToggleMute}
            onToggleHibernate={handleToggleHibernate}
            onOpenSplit={handleOpenSplit}
            onCloseTab={handleCloseTab}
            t={t}
          />
        ) : (
          <div
            ref={gridRef}
            id="aether-switcher-tabpanel-grid"
            role="tabpanel"
            aria-labelledby="aether-switcher-tab-grid"
            className="flex-1 overflow-y-auto p-4 grid grid-cols-1 sm:grid-cols-2 md:grid-cols-3 gap-3"
          >
            {filteredTabs.length === 0 ? (
              <div className="col-span-full py-12 text-center text-body text-chrome-muted">
                {t('switcher.noMatches')}
              </div>
            ) : (
              filteredTabs.map((tab, idx) => (
                <VisualTabGridCard
                  key={tab.id}
                  tab={tab}
                  ws={workspaces.find((w) => w.id === tab.workspaceId)}
                  selected={idx === selectedIdx}
                  cardRef={(el) => {
                    cardRefs.current[idx] = el;
                  }}
                  t={t}
                  onSelect={() => setSelectedIdx(idx)}
                  onActivate={() => void activateTabById(tab.id, tab.workspaceId)}
                  onToggleMute={() => handleToggleMute(tab.id)}
                  onToggleHibernate={() => handleToggleHibernate(tab)}
                  onOpenSplit={() => handleOpenSplit(tab.id)}
                  onClose={() => handleCloseTab(tab.id)}
                />
              ))
            )}
          </div>
        )}
      </div>
    </div>
  );

  return <FloatingLayerPortal>{modalNode}</FloatingLayerPortal>;
};
