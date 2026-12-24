import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { FloatingLayerPortal } from './FloatingLayerPortal';
import {
  Columns2,
  Kanban,
  Layers,
  LayoutGrid,
  Moon,
  Search,
  Volume2,
  VolumeX,
  Wand2,
  X,
} from 'lucide-react';
import type { Tab, TabGroupColor } from '@shared/types';
import { SiteFavicon } from './chrome/SiteFavicon';
import { useApi, useOverlayCore, useTabsCore, useToast } from '../store/useBrowserStore';
import { tl, useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';
import {
  formatKB,
  fuzzyMatch,
  getDisplayTabTitle,
  getHostname,
  isInternalUrl,
} from '../utils/format';
import { getGroupColorHex } from '../utils/theme';
import { getLocalizedWorkspaceName } from './TabItem';
import { SwitcherCardThumbnail, VisualTabGridCard } from './VisualTabGridCard';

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
  const { tabs, tabGroups, activeTabId, activeWorkspaceId, workspaces } = useTabsCore();
  const { visualSwitcherOpen, setVisualSwitcherOpen } = useOverlayCore();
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
  const activeTabIdRef = useRef(activeTabId);
  activeTabIdRef.current = activeTabId;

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

  const filteredTabsRef = useRef(filteredTabs);
  filteredTabsRef.current = filteredTabs;
  const boardOrderRef = useRef<Tab[]>([]);
  const boardColumnTabsRef = useRef<Tab[][]>([]);
  const boardTabIndexMapRef = useRef<Map<string, number>>(new Map());
  const viewModeRef = useRef(viewMode);
  viewModeRef.current = viewMode;
  const selectedIdxRef = useRef(selectedIdx);
  selectedIdxRef.current = selectedIdx;

  const switchViewMode = useCallback((nextMode: 'board' | 'grid') => {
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
  }, []);

  useFocusTrap(visualSwitcherOpen, dialogRef, {
    initialFocusRef: searchInputRef,
    onEscape: () => setVisualSwitcherOpen(false),
  });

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
  }, [visualSwitcherOpen]);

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
  }, [visualSwitcherOpen, selectedIdx, viewMode]);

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
              const targetIdx = targetTab ? boardTabIndexMapRef.current.get(targetTab.id) : undefined;
              if (targetIdx !== undefined) {
                moveSelection(targetIdx, activeList);
                return;
              }
            }
          }
        }
        moveSelection((selectedIdx + logicalDelta + activeList.length) % activeList.length, activeList);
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
  }, [visualSwitcherOpen, selectedIdx, activateTabById, getGridCols]);

  const sleepingCount = useMemo(
    () => filteredTabs.filter((tab) => tab.isHibernated || tab.isSuspended).length,
    [filteredTabs]
  );

  const boardColumns = useMemo(() => {
    const groupMap = new Map(tabGroups.map((g) => [g.id, g]));
    const cols: Array<{
      id: string;
      title: string;
      colorHex: string;
      tabs: Tab[];
    }> = [];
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
            colorHex: ws ? getGroupColorHex(ws.color) : '#6366f1',
            tabs: list,
          });
        }
      } else {
        cols.push({
          id: 'ungrouped',
          title: t('tabsBoard.ungrouped'),
          colorHex: '#0d9488',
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
  boardOrderRef.current = orderedBoardTabs;
  boardColumnTabsRef.current = boardColumnTabs;
  const boardTabIndexMap = useMemo(
    () => new Map(orderedBoardTabs.map((tab, idx) => [tab.id, idx])),
    [orderedBoardTabs]
  );
  boardTabIndexMapRef.current = boardTabIndexMap;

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
        <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2 px-5 py-2.5 border-b border-chrome shrink-0">
          <div className="flex items-center gap-2.5 shrink-0 min-w-0">
            <Layers className="w-4 h-4 text-accent shrink-0" />
            <div className="min-w-0">
              <div className="text-[14px] font-semibold leading-tight">{t('tabsBoard.title')}</div>
              <div className="text-micro text-chrome-muted tabular-nums whitespace-nowrap">
                {t('tabsBoard.summary', {
                  total: String(filteredTabs.length),
                  groups: String(boardColumns.length),
                  sleeping: String(sleepingCount),
                })}
              </div>
            </div>
          </div>

          <div className="flex-1 min-w-[140px] max-w-[240px] flex items-center gap-1.5 h-8 px-2.5 rounded-ae-lg bg-chrome-bg border border-chrome focus-within:border-accent">
            <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
            <input
              ref={searchInputRef}
              value={filterQuery}
              onChange={(e) => setFilterQuery(e.target.value)}
              placeholder={t('switcher.filterPlaceholder')}
              aria-label={t('switcher.filterPlaceholder')}
              className="w-full bg-transparent text-caption text-chrome outline-none placeholder:text-chrome-muted"
            />
            {filterQuery && (
              <button
                type="button"
                aria-label={t('common.clear')}
                onClick={() => setFilterQuery('')}
                className="p-0.5 rounded-ae-xs text-chrome-muted hover:text-chrome"
              >
                <X className="w-3 h-3" />
              </button>
            )}
          </div>

          <div className="flex items-center gap-1.5 shrink-0">
            <div
              ref={viewTablistRef}
              role="tablist"
              aria-label={t('tabsBoard.title')}
              onKeyDown={(e) => {
                if (
                  e.key !== 'ArrowLeft' &&
                  e.key !== 'ArrowRight' &&
                  e.key !== 'Home' &&
                  e.key !== 'End'
                ) {
                  return;
                }
                e.preventDefault();
                e.stopPropagation();
                const modes: ReadonlyArray<'board' | 'grid'> = ['board', 'grid'];
                let nextMode: 'board' | 'grid';
                if (e.key === 'Home') {
                  nextMode = 'board';
                } else if (e.key === 'End') {
                  nextMode = 'grid';
                } else {
                  const visualDelta = e.key === 'ArrowRight' ? 1 : -1;
                  const logicalDelta = isDocumentRtl() ? -visualDelta : visualDelta;
                  const curIdx = modes.indexOf(viewMode);
                  const nextIdx = Math.max(0, Math.min(modes.length - 1, curIdx + logicalDelta));
                  nextMode = modes[nextIdx] ?? viewMode;
                }
                switchViewMode(nextMode);
                e.currentTarget
                  .querySelector<HTMLButtonElement>(`#aether-switcher-tab-${nextMode}`)
                  ?.focus();
              }}
              className="inline-flex items-center p-0.5 rounded-ae-md bg-tonal-surface border border-chrome"
            >
              <button
                id="aether-switcher-tab-board"
                type="button"
                role="tab"
                aria-label={tl(t, 'tabsBoard.viewBoard', 'Board view')}
                aria-selected={viewMode === 'board'}
                aria-controls="aether-switcher-tabpanel-board"
                tabIndex={viewMode === 'board' ? 0 : -1}
                onClick={() => switchViewMode('board')}
                title={tl(t, 'tabsBoard.viewBoard', 'Board view')}
                className={`h-6 px-2 rounded-ae-sm text-micro font-medium inline-flex items-center gap-1 transition-colors duration-ae-micro ease-ae-out ${
                  viewMode === 'board'
                    ? 'bg-tonal-surface-lowest text-chrome shadow-ae-rest'
                    : 'text-chrome-muted hover:text-chrome'
                }`}
              >
                <Kanban className="w-3 h-3" />
                <span className="hidden lg:inline">{tl(t, 'tabsBoard.viewBoard', 'Board view')}</span>
              </button>
              <button
                id="aether-switcher-tab-grid"
                type="button"
                role="tab"
                aria-label={tl(t, 'tabsBoard.viewGrid', 'Grid view')}
                aria-selected={viewMode === 'grid'}
                aria-controls="aether-switcher-tabpanel-grid"
                tabIndex={viewMode === 'grid' ? 0 : -1}
                onClick={() => switchViewMode('grid')}
                title={tl(t, 'tabsBoard.viewGrid', 'Grid view')}
                className={`h-6 px-2 rounded-ae-sm text-micro font-medium inline-flex items-center gap-1 transition-colors duration-ae-micro ease-ae-out ${
                  viewMode === 'grid'
                    ? 'bg-tonal-surface-lowest text-chrome shadow-ae-rest'
                    : 'text-chrome-muted hover:text-chrome'
                }`}
              >
                <LayoutGrid className="w-3 h-3" />
                <span className="hidden lg:inline">{tl(t, 'tabsBoard.viewGrid', 'Grid view')}</span>
              </button>
            </div>

            <button
              type="button"
              onClick={async () => {
                try {
                  const count = await api.tabs.hibernateInactive();
                  showToast(
                    count > 0 ? `${count} ${t('tabs.hibernated')}` : t('eco.hibernateNow'),
                    'success'
                  );
                } catch {
                  showToast(t('common.actionFailed'), 'error');
                }
              }}
              className="hidden sm:inline-flex items-center gap-1.5 h-7 px-2.5 rounded-ae-md bg-tonal-teal-soft text-tonal-on-teal-soft hover:opacity-90 text-micro font-semibold whitespace-nowrap shrink-0 transition-opacity duration-ae-micro ease-ae-out"
            >
              <Moon className="w-3 h-3" />
              <span>{t('tabsBoard.sleepIdle')}</span>
            </button>

            <button
              type="button"
              disabled={groupingBusy}
              onClick={() => void handleAutoGroup()}
              className="hidden md:inline-flex items-center gap-1.5 h-7 px-2.5 rounded-ae-md bg-accent text-accent-fg hover:opacity-95 disabled:opacity-60 text-micro font-semibold whitespace-nowrap shrink-0 transition-opacity duration-ae-micro ease-ae-out"
            >
              <Wand2 className="w-3 h-3" />
              <span>{t('tabsBoard.autoGroup')}</span>
            </button>

            <button
              type="button"
              aria-label={t('common.close')}
              onClick={() => setVisualSwitcherOpen(false)}
              className="btn-ghost w-7 h-7 shrink-0"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Workspace & State Filter Pills */}
        <div className="flex items-center gap-1.5 px-5 py-2 border-b border-chrome bg-chrome-bg/50 overflow-x-auto no-scrollbar shrink-0">
          <button
            type="button"
            aria-pressed={scopeFilter === 'all'}
            onClick={() => setScopeFilter('all')}
            className={`px-2.5 py-1 rounded-full text-micro font-medium border shrink-0 transition-colors ${
              scopeFilter === 'all'
                ? 'bg-accent text-[var(--aether-accent-fg)] border-transparent font-semibold'
                : 'bg-chrome-surface border-chrome text-chrome-secondary hover:text-chrome'
            }`}
          >
            {t('switcher.allWorkspaces')} ({tabs.length})
          </button>

          {workspaces.map((ws) => {
            const count = tabs.filter((tab) => tab.workspaceId === ws.id).length;
            if (count === 0) return null;
            const hex = getGroupColorHex(ws.color);
            const active = scopeFilter === ws.id;
            return (
              <button
                key={ws.id}
                type="button"
                aria-pressed={active}
                onClick={() => setScopeFilter(ws.id)}
                className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full text-micro font-medium border shrink-0 transition-colors ${
                  active
                    ? 'bg-accent-soft border-accent text-accent font-semibold'
                    : 'bg-chrome-surface border-chrome text-chrome-secondary hover:text-chrome'
                }`}
              >
                <span className="w-2 h-2 rounded-full" style={{ backgroundColor: hex }} />
                <span>{getLocalizedWorkspaceName(ws, t)}</span>
                <span className="text-chrome-muted tabular-nums">{count}</span>
              </button>
            );
          })}

          <button
            type="button"
            aria-pressed={scopeFilter === 'audible'}
            onClick={() => setScopeFilter('audible')}
            className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-full text-micro font-medium border shrink-0 transition-colors ${
              scopeFilter === 'audible'
                ? 'bg-accent-soft border-accent text-accent font-semibold'
                : 'bg-chrome-surface border-chrome text-chrome-secondary hover:text-chrome'
            }`}
          >
            <Volume2 className="w-3 h-3 text-[var(--aether-success-fg)]" />
            <span>{t('switcher.audibleOnly')}</span>
          </button>

          <button
            type="button"
            aria-pressed={scopeFilter === 'sleeping'}
            onClick={() => setScopeFilter('sleeping')}
            className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-full text-micro font-medium border shrink-0 transition-colors ${
              scopeFilter === 'sleeping'
                ? 'bg-accent-soft border-accent text-accent font-semibold'
                : 'bg-chrome-surface border-chrome text-chrome-secondary hover:text-chrome'
            }`}
          >
            <Moon className="w-3 h-3 text-[var(--aether-warning-fg)]" />
            <span>{t('switcher.sleepingOnly')}</span>
          </button>
        </div>

        {viewMode === 'board' ? (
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
                const featuredTab =
                  col.tabs.find((item) => item.id === activeTabId) ?? col.tabs[0];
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
                        <h3 className="text-body font-semibold text-chrome truncate">
                          {col.title}
                        </h3>
                      </div>
                      <span className="font-mono text-micro tabular-nums px-2 py-0.5 rounded-ae-xs bg-[var(--aether-tonal-surface-lowest)] text-chrome-muted shrink-0">
                        {t('tabsBoard.tabCount', { count: String(col.tabs.length) })}
                      </span>
                    </header>

                    {/* Featured Live Preview Card */}
                    <div
                      className={`rounded-ae-lg bg-tonal-surface-lowest p-3 border shadow-ae-bento transition-colors duration-ae-micro ease-ae-out space-y-2 ${
                        featuredSelected
                          ? 'border-accent'
                          : 'border-chrome hover:border-chrome-strong'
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
                        onFocus={() => setSelectedIdx(featuredBoardIdx)}
                        onClick={() =>
                          void activateTabById(featuredTab.id, featuredTab.workspaceId)
                        }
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
                            aria-label={
                              featuredTab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')
                            }
                            title={featuredTab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
                            onClick={() =>
                              void api.tabs
                                .toggleMute(featuredTab.id)
                                .catch(() => showToast(t('common.actionFailed'), 'error'))
                            }
                            className="p-1 rounded-ae-xs hover:bg-chrome-surface text-chrome-muted hover:text-chrome"
                          >
                            {featuredTab.isMuted ? (
                              <VolumeX className="w-3 h-3 text-[var(--aether-danger-fg)]" />
                            ) : (
                              <Volume2 className="w-3 h-3" />
                            )}
                          </button>
                          <button
                            type="button"
                            aria-label={
                              featuredTab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')
                            }
                            title={featuredTab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
                            onClick={() => {
                              const op = featuredTab.isHibernated
                                ? api.tabs.wake(featuredTab.id)
                                : api.tabs.hibernate(featuredTab.id);
                              void op.catch(() => showToast(t('common.actionFailed'), 'error'));
                            }}
                            className="p-1 rounded-ae-xs hover:bg-chrome-surface text-[var(--aether-warning-fg)]"
                          >
                            <Moon className="w-3 h-3" />
                          </button>
                          <button
                            type="button"
                            aria-label={t('tabs.openSplit')}
                            title={t('tabs.openSplit')}
                            onClick={async () => {
                              try {
                                await api.splitView.enable(undefined, featuredTab.id);
                                setVisualSwitcherOpen(false);
                              } catch {
                                showToast(t('common.actionFailed'), 'error');
                              }
                            }}
                            className="p-1 rounded-ae-xs hover:bg-chrome-surface text-accent"
                          >
                            <Columns2 className="w-3 h-3" />
                          </button>
                          {!featuredTab.isPinned && (
                            <button
                              type="button"
                              aria-label={t('tabs.closeTab')}
                              title={t('tabs.closeTab')}
                              onClick={() =>
                                void api.tabs
                                  .close(featuredTab.id)
                                  .catch(() => showToast(t('common.actionFailed'), 'error'))
                              }
                              className="p-1 rounded-ae-xs hover:bg-status-danger-bg text-status-danger-fg"
                            >
                              <X className="w-3 h-3" />
                            </button>
                          )}
                        </div>
                      </div>
                    </div>

                    {/* Compact Tab Rows */}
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
                                rowSelected
                                  ? 'border-accent'
                                  : 'border-chrome hover:border-chrome-strong'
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
                                onFocus={() => setSelectedIdx(boardTabIndexMap.get(tab.id) ?? 0)}
                                onClick={() => void activateTabById(tab.id, tab.workspaceId)}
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
                                  onClick={() =>
                                    void api.tabs
                                      .close(tab.id)
                                      .catch(() => showToast(t('common.actionFailed'), 'error'))
                                  }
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
                onToggleMute={() => {
                  void api.tabs
                    .toggleMute(tab.id)
                    .catch(() => showToast(t('common.actionFailed'), 'error'));
                }}
                onToggleHibernate={() => {
                  const op = tab.isHibernated
                    ? api.tabs.wake(tab.id)
                    : api.tabs.hibernate(tab.id);
                  void op.catch(() => showToast(t('common.actionFailed'), 'error'));
                }}
                onOpenSplit={() => {
                  void (async () => {
                    try {
                      await api.splitView.enable(undefined, tab.id);
                      setVisualSwitcherOpen(false);
                    } catch {
                      showToast(t('common.actionFailed'), 'error');
                    }
                  })();
                }}
                onClose={() => {
                  void api.tabs
                    .close(tab.id)
                    .catch(() => showToast(t('common.actionFailed'), 'error'));
                }}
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
