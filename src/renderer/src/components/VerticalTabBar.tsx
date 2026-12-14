import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Activity,
  ArrowLeft,
  ArrowRight,
  BookOpen,
  ChevronDown,
  ChevronRight,
  Columns2,
  Download,
  Globe,
  Headphones,
  Layers,
  LayoutGrid,
  Maximize2,
  Moon,
  PanelLeftClose,
  PanelLeftOpen,
  Pause,
  Play,
  Plus,
  RotateCw,
  Search,
  Settings,
  SlidersHorizontal,
  Sparkles,
  Volume2,
  VolumeX,
  X,
} from 'lucide-react';
import type { Tab, TabGroup } from '@shared/types';
import {
  useApi,
  useOmniboxOverlay,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
  useToast,
} from '../store/useBrowserStore';
import { segmentUnpinnedIntoIslands, useTabIslands } from '../store/tabIslands';
import { startWindowDrag } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { getTabDragTransformStyle, useTabDrag } from '../hooks/useTabDrag';
import { useWindowDragHandle } from '../hooks/useWindowDragHandle';
import { getGroupColorHex, normalizeHexColor } from '../utils/theme';
import { getHostname, isInternalUrl } from '../utils/format';
import { renderWorkspaceIcon } from './chrome/ToolbarPrimitives';
import { SiteFavicon } from './chrome/SiteFavicon';
import { PrivateModeBadge } from './chrome/PrivateModeBadge';
import { setControlCenterAnchorSource } from './popovers/usePopoverAnchor';
import { TabDragGhost, TabHoverCard } from './TabHoverCard';
import {
  clearTabSelection,
  getLocalizedWorkspaceName,
  pruneTabSelection,
  selectTabRange,
  TabItem,
  toggleTabSelection,
  useSelectedTabIds,
} from './TabItem';
import { TabGroupContextMenu, type GroupContextMenuState } from './TabGroupContextMenu';

const VERTICAL_WIDTH_KEY = 'aether.verticalTabsWidth';
const DEFAULT_VERTICAL_WIDTH = 244;
const MIN_VERTICAL_WIDTH = 180;
const MAX_VERTICAL_WIDTH = 380;
const VERTICAL_ROW_CONTAINMENT: React.CSSProperties = {
  contentVisibility: 'auto',
  containIntrinsicSize: 'auto 36px',
};

function loadSavedVerticalWidth(): number {
  try {
    const raw = localStorage.getItem(VERTICAL_WIDTH_KEY);
    if (!raw) return DEFAULT_VERTICAL_WIDTH;
    const n = Number(raw);
    if (Number.isFinite(n)) {
      return Math.max(MIN_VERTICAL_WIDTH, Math.min(MAX_VERTICAL_WIDTH, Math.round(n)));
    }
  } catch {
    // ignore storage errors
  }
  return DEFAULT_VERTICAL_WIDTH;
}

export const VerticalTabBar: React.FC = React.memo(() => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const {
    tabs,
    workspaceTabs,
    activeTab,
    activeTabId,
    tabGroups,
    workspaces,
    activeWorkspace,
    activeWorkspaceId,
    splitView,
    openInternalPage,
    toggleReaderMode,
  } = useTabsCore();
  const {
    sidebarPanel,
    setSidebarPanel,
    verticalTabsCollapsed,
    setVerticalTabsCollapsed,
    activePopover,
    setActivePopover,
    tabContextMenu,
    setTabContextMenu,
    zenMode,
    setZenMode,
    readerContent,
    focusOmnibox,
    closeAllOverlays,
    invalidateCutouts,
  } = useOverlayCore();
  const { omniboxDropdownOpen } = useOmniboxOverlay();
  const { showToast } = useToast();
  const selectedTabIds = useSelectedTabIds();

  const { t } = useI18n();
  const listRef = useRef<HTMLDivElement>(null);
  const activeTabIdRef = useRef(activeTabId);
  activeTabIdRef.current = activeTabId;
  const userToggledRef = useRef(false);
  const ecoReducedMotion = settings.eco.mode === 'eco' || settings.eco.mode === 'ultra-eco';
  const [filter, setFilter] = useState('');
  const [widthPx, setWidthPx] = useState<number>(() => loadSavedVerticalWidth());
  const [isResizing, setIsResizing] = useState(false);

  useEffect(() => {
    if (typeof window === 'undefined') return;
    window.dispatchEvent(new CustomEvent('aether:sync-insets'));
  }, [widthPx, verticalTabsCollapsed]);
  const resizeCleanupRef = useRef<(() => void) | null>(null);
  const [hoverInfo, setHoverInfo] = useState<{ tabId: string; rect: DOMRect } | null>(null);
  const [groupContextMenu, setGroupContextMenu] = useState<GroupContextMenuState | null>(null);
  const [externalDropPreview, setExternalDropPreview] = useState<{
    active: boolean;
    ratio?: number;
  }>({ active: false });
  const hoverTimerRef = useRef<number | null>(null);
  const lastHoverClosedAtRef = useRef<number>(0);

  useEffect(() => {
    return api.on.tabDropPreview((payload) => {
      setExternalDropPreview(payload);
    });
  }, [api]);

  const clearHoverTimer = useCallback(() => {
    if (hoverTimerRef.current !== null) {
      window.clearTimeout(hoverTimerRef.current);
      hoverTimerRef.current = null;
    }
  }, []);

  useEffect(
    () => () => {
      clearHoverTimer();
      resizeCleanupRef.current?.();
    },
    [clearHoverTimer]
  );

  useEffect(() => {
    const validIds = new Set(workspaceTabs.map((tab) => tab.id));
    pruneTabSelection(validIds);
  }, [workspaceTabs]);

  useEffect(() => {
    const onBlur = () => {
      clearHoverTimer();
      setHoverInfo(null);
    };
    window.addEventListener('blur', onBlur);
    return () => window.removeEventListener('blur', onBlur);
  }, [clearHoverTimer]);

  const {
    ungroupedDomains,
    collapsedDomains,
    ungroupIslandDomain,
    regroupAllIslands,
    toggleIslandCollapsed,
  } = useTabIslands();

  useEffect(() => {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return;
    const mq = window.matchMedia('(max-width: 899px)');
    const sync = (matches: boolean) => {
      if (matches) {
        setVerticalTabsCollapsed(true);
      } else if (!userToggledRef.current) {
        setVerticalTabsCollapsed(false);
      }
    };
    sync(mq.matches);
    const onChange = (e: MediaQueryListEvent) => {
      userToggledRef.current = false;
      sync(e.matches);
    };
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, [setVerticalTabsCollapsed]);

  const handleReorder = useCallback(
    async (fromId: string, toId: string, placeAfter: boolean) => {
      await api.tabs.reorder(fromId, toId, placeAfter);
    },
    [api]
  );

  const handleDetachToWindow = useCallback(
    async (tabId: string, pos: { screenX: number; screenY: number }) => {
      await api.tabs.detachToWindow(tabId, pos);
    },
    [api]
  );

  const handleDragHoverChange = useCallback(
    (active: boolean) => {
      void api.tabs.dragHover(active);
    },
    [api]
  );

  const { dragState, handleTabPointerDown, lastDragEndedAtRef } = useTabDrag({
    orientation: 'vertical',
    stripRef: listRef,
    totalWindowTabCount: tabs.length,
    onReorder: handleReorder,
    onDetachToWindow: handleDetachToWindow,
    onStartWindowDrag: startWindowDrag,
    onDragHoverChange: handleDragHoverChange,
  });

  const dragStateRef = useRef(dragState);
  dragStateRef.current = dragState;
  const hoverSuppressedRef = useRef(false);
  hoverSuppressedRef.current = Boolean(
    dragState ||
      activePopover !== 'none' ||
      tabContextMenu !== null ||
      groupContextMenu !== null ||
      omniboxDropdownOpen
  );

  useEffect(() => {
    if (
      dragState ||
      activePopover !== 'none' ||
      tabContextMenu !== null ||
      groupContextMenu !== null ||
      omniboxDropdownOpen
    ) {
      clearHoverTimer();
      setHoverInfo(null);
    }
  }, [dragState, activePopover, tabContextMenu, groupContextMenu, omniboxDropdownOpen, clearHoverTimer]);

  const handleHoverStart = useCallback(
    (tab: Tab, rect: DOMRect) => {
      if (
        dragStateRef.current ||
        hoverSuppressedRef.current ||
        Date.now() - (lastDragEndedAtRef?.current ?? 0) < 250
      ) {
        return;
      }
      clearHoverTimer();
      const recentSwitch = Date.now() - lastHoverClosedAtRef.current < 160;
      if (recentSwitch) {
        setHoverInfo({ tabId: tab.id, rect });
        return;
      }
      hoverTimerRef.current = window.setTimeout(() => {
        hoverTimerRef.current = null;
        setHoverInfo({ tabId: tab.id, rect });
      }, 300);
    },
    [lastDragEndedAtRef, clearHoverTimer]
  );

  const handleHoverEnd = useCallback(
    (tabId: string) => {
      clearHoverTimer();
      setHoverInfo((prev) => {
        if (prev && prev.tabId === tabId) {
          lastHoverClosedAtRef.current = Date.now();
          return null;
        }
        return prev;
      });
    },
    [clearHoverTimer]
  );

  const filteredTabs = useMemo(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return workspaceTabs;
    return workspaceTabs.filter(
      (tab) => tab.title.toLowerCase().includes(q) || tab.url.toLowerCase().includes(q)
    );
  }, [workspaceTabs, filter]);

  const pinnedTabs = useMemo(() => filteredTabs.filter((tab) => tab.isPinned), [filteredTabs]);
  const unpinnedTabs = useMemo(() => filteredTabs.filter((tab) => !tab.isPinned), [filteredTabs]);
  const pinnedIds = useMemo(() => pinnedTabs.map((tab) => tab.id), [pinnedTabs]);
  const workspaceGroups = useMemo(
    () => tabGroups.filter((g) => g.workspaceId === activeWorkspaceId),
    [tabGroups, activeWorkspaceId]
  );
  const groupMap = useMemo(() => {
    const map = new Map<string, TabGroup>();
    for (const g of workspaceGroups) map.set(g.id, g);
    return map;
  }, [workspaceGroups]);

  type VerticalUnpinnedEntry =
    | {
        kind: 'group';
        key: string;
        group: TabGroup;
        tabs: Tab[];
        totalCount: number;
        collapsed: boolean;
      }
    | { kind: 'single'; key: string; tab: Tab }
    | { kind: 'island'; key: string; islandKey: string; colorHex: string; tabs: Tab[] };

  // Build render entries in exact unpinnedTabs order so ungrouped tabs dragged above groups never snap back
  const verticalUnpinnedEntries = useMemo<VerticalUnpinnedEntry[]>(() => {
    const entries: VerticalUnpinnedEntry[] = [];
    const groupCounts = new Map<string, number>();
    for (const tab of unpinnedTabs) {
      if (tab.groupId && groupMap.has(tab.groupId)) {
        groupCounts.set(tab.groupId, (groupCounts.get(tab.groupId) ?? 0) + 1);
      }
    }
    const seenCollapsedGroups = new Set<string>();
    const hasFilter = Boolean(filter.trim());

    let i = 0;
    while (i < unpinnedTabs.length) {
      const tab = unpinnedTabs[i];
      if (!tab) break;
      if (tab.groupId && groupMap.has(tab.groupId)) {
        const grp = groupMap.get(tab.groupId)!;
        let j = i + 1;
        while (j < unpinnedTabs.length && unpinnedTabs[j]?.groupId === grp.id) {
          j++;
        }
        const segmentTabs = unpinnedTabs.slice(i, j);
        const totalCount = groupCounts.get(grp.id) ?? segmentTabs.length;
        const isGroupCollapsed = grp.collapsed && !hasFilter;
        if (isGroupCollapsed) {
          if (!seenCollapsedGroups.has(grp.id)) {
            seenCollapsedGroups.add(grp.id);
            entries.push({
              kind: 'group',
              key: `v-grp-${grp.id}-${i}`,
              group: grp,
              tabs: segmentTabs,
              totalCount,
              collapsed: true,
            });
          }
        } else {
          entries.push({
            kind: 'group',
            key: `v-grp-${grp.id}-${i}`,
            group: grp,
            tabs: segmentTabs,
            totalCount,
            collapsed: false,
          });
        }
        i = j;
        continue;
      }

      let j = i + 1;
      while (j < unpinnedTabs.length) {
        const next = unpinnedTabs[j];
        if (!next || (next.groupId && groupMap.has(next.groupId))) break;
        j++;
      }
      const ungroupedRun = unpinnedTabs.slice(i, j);
      const segments = segmentUnpinnedIntoIslands(
        ungroupedRun,
        settings.autoTabIslands,
        ungroupedDomains
      );
      for (const seg of segments) {
        if (seg.type === 'single') {
          entries.push({ kind: 'single', key: seg.tab.id, tab: seg.tab });
        } else {
          entries.push({
            kind: 'island',
            key: `v-island-${seg.key}-${i}-${seg.startIndex}`,
            islandKey: seg.key,
            colorHex: seg.colorHex,
            tabs: seg.tabs,
          });
        }
      }
      i = j;
    }
    return entries;
  }, [unpinnedTabs, groupMap, filter, settings.autoTabIslands, ungroupedDomains]);

  // Exact DOM-ordered visible unpinned tab IDs for useTabDrag & shift-selection
  const visibleUnpinnedIds = useMemo(() => {
    const ids: string[] = [];
    for (const entry of verticalUnpinnedEntries) {
      if (entry.kind === 'group') {
        if (!entry.collapsed) {
          for (const tab of entry.tabs) ids.push(tab.id);
        }
      } else if (entry.kind === 'single') {
        ids.push(entry.tab.id);
      } else {
        const hasActive = entry.tabs.some((x) => x.id === activeTabId);
        const isCollapsed = Boolean(collapsedDomains[entry.islandKey]) && !hasActive;
        if (!isCollapsed || verticalTabsCollapsed) {
          for (const tab of entry.tabs) ids.push(tab.id);
        }
      }
    }
    return ids;
  }, [verticalUnpinnedEntries, activeTabId, collapsedDomains, verticalTabsCollapsed]);

  const allVisibleTabIds = useMemo(
    () => [...pinnedIds, ...visibleUnpinnedIds],
    [pinnedIds, visibleUnpinnedIds]
  );
  const focusableTabId = useMemo(
    () =>
      activeTabId && allVisibleTabIds.includes(activeTabId)
        ? activeTabId
        : (allVisibleTabIds[0] ?? null),
    [activeTabId, allVisibleTabIds]
  );

  const selectedSet = useMemo(() => new Set(selectedTabIds), [selectedTabIds]);

  const handleActivate = useCallback(
    (id: string) => {
      clearTabSelection();
      closeAllOverlays(activeTabIdRef.current);
      api.tabs.activate(id);
    },
    [api, closeAllOverlays]
  );

  const handleMultiSelect = useCallback(
    (e: React.PointerEvent<HTMLDivElement>, tab: Tab) => {
      if (e.shiftKey) {
        selectTabRange(allVisibleTabIds, tab.id, activeTabIdRef.current);
      } else if (e.ctrlKey || e.metaKey) {
        toggleTabSelection(tab.id, activeTabIdRef.current);
      }
    },
    [allVisibleTabIds]
  );

  useEffect(() => {
    const container = listRef.current;
    if (!container || !activeTabId) return;
    const activeEl = container.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]');
    activeEl?.scrollIntoView({
      behavior: ecoReducedMotion ? 'auto' : 'smooth',
      block: 'nearest',
    });
  }, [activeTabId, workspaceTabs.length, ecoReducedMotion]);

  useEffect(() => {
    const container = listRef.current;
    if (!container) return;
    const onScroll = () => {
      clearHoverTimer();
      setHoverInfo(null);
    };
    container.addEventListener('scroll', onScroll, { passive: true });
    return () => container.removeEventListener('scroll', onScroll);
  }, [clearHoverTimer]);

  const handleClose = useCallback((id: string) => api.tabs.close(id), [api]);
  const handleToggleMute = useCallback((id: string) => api.tabs.toggleMute(id), [api]);
  const handleContextMenu = useCallback(
    (e: React.MouseEvent, tabId: string) => {
      e.preventDefault();
      setGroupContextMenu(null);
      setTabContextMenu({ tabId, x: e.clientX, y: e.clientY });
    },
    [setTabContextMenu]
  );

  const hibernatedCount = useMemo(
    () => workspaceTabs.filter((tab) => tab.isHibernated).length,
    [workspaceTabs]
  );

  const nowPlayingTab = useMemo(
    () =>
      workspaceTabs.find((tab) => tab.isAudible) ??
      tabs.find((tab) => tab.isAudible) ??
      workspaceTabs.find((tab) => tab.mediaPaused || tab.isMuted) ??
      tabs.find((tab) => tab.mediaPaused || tab.isMuted) ??
      null,
    [tabs, workspaceTabs]
  );

  const workspaceTabCounts = useMemo(() => {
    const counts = new Map<string, number>();
    for (const tab of tabs) {
      counts.set(tab.workspaceId, (counts.get(tab.workspaceId) ?? 0) + 1);
    }
    return counts;
  }, [tabs]);

  const framedCanvas = settings.framedCanvas ?? true;
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const isNarrowWidth = widthPx < 220;
  const isCompactQuickRow = widthPx < 216;

  const handleResizePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || verticalTabsCollapsed) return;
    e.preventDefault();
    resizeCleanupRef.current?.();
    const startX = e.clientX;
    const startWidth = widthPx;
    const targetEl = e.currentTarget;
    const pointerId = e.pointerId;
    setIsResizing(true);
    try {
      targetEl.setPointerCapture(pointerId);
    } catch {
      // ignore synthetic events
    }

    let latestWidth = startWidth;
    let pendingWidth = startWidth;
    let rafId: number | null = null;
    const onMove = (ev: PointerEvent) => {
      const next = Math.max(
        MIN_VERTICAL_WIDTH,
        Math.min(MAX_VERTICAL_WIDTH, Math.round(startWidth + (ev.clientX - startX)))
      );
      latestWidth = next;
      pendingWidth = next;
      if (rafId === null) {
        rafId = window.requestAnimationFrame(() => {
          rafId = null;
          setWidthPx(pendingWidth);
        });
      }
    };
    const cleanup = () => {
      if (rafId !== null) {
        window.cancelAnimationFrame(rafId);
        rafId = null;
      }
      setIsResizing(false);
      window.removeEventListener('pointermove', onMove, true);
      window.removeEventListener('pointerup', onUp, true);
      window.removeEventListener('pointercancel', onUp, true);
      window.removeEventListener('blur', onUp);
      try {
        if (targetEl.hasPointerCapture?.(pointerId)) {
          targetEl.releasePointerCapture(pointerId);
        }
      } catch {
        // ignore
      }
      if (resizeCleanupRef.current === cleanup) {
        resizeCleanupRef.current = null;
      }
    };
    const onUp = () => {
      cleanup();
      setWidthPx(latestWidth);
      try {
        localStorage.setItem(VERTICAL_WIDTH_KEY, String(latestWidth));
      } catch {
        // ignore
      }
      window.dispatchEvent(new CustomEvent('aether:sync-insets'));
      invalidateCutouts?.();
    };
    resizeCleanupRef.current = cleanup;
    window.addEventListener('pointermove', onMove, true);
    window.addEventListener('pointerup', onUp, true);
    window.addEventListener('pointercancel', onUp, true);
    window.addEventListener('blur', onUp);
  };

  const hoveredTab = hoverInfo ? tabs.find((tab) => tab.id === hoverInfo.tabId) ?? null : null;
  const isClassicVertical =
    (settings.chromeStyle ?? 'island') === 'classic' && settings.tabLayout === 'vertical';
  const handleHeaderMouseDown = useWindowDragHandle({
    onToggleMaximize: () => api.window.toggleMaximize(),
    tabId: activeTabId ?? undefined,
    disabled: isClassicVertical,
  });

  return (
    <aside
      style={!verticalTabsCollapsed ? { width: `${widthPx}px` } : undefined}
      className={`relative flex flex-col shrink-0 select-none ${
        framedCanvas
          ? `rounded-2xl border border-chrome ${ecoReducedMotion ? 'bg-chrome-bg surface-specular' : 'aether-glass'}`
          : `${ecoReducedMotion ? 'bg-chrome-bg' : 'aether-glass'} border-t border-r border-chrome`
      } ${verticalTabsCollapsed ? 'w-14' : ''}`}
    >
      {/* Top Draggable Aura Navigation & Workspace Switcher Row */}
      <div
        onMouseDown={isClassicVertical ? undefined : handleHeaderMouseDown}
        className={`flex items-center gap-1 pt-2 pb-1.5 border-b border-chrome ${
          isClassicVertical && !verticalTabsCollapsed ? 'justify-end' : 'justify-between'
        } ${isNarrowWidth && !verticalTabsCollapsed ? 'px-2' : 'px-2.5'}`}
      >
        {!verticalTabsCollapsed && !isClassicVertical && (
          <div className="flex items-center gap-0.5 shrink-0">
            <button
              type="button"
              disabled={!activeTab?.canGoBack}
              onClick={() => {
                if (activeTabId) void api.tabs.goBack(activeTabId);
              }}
              aria-label={t('toolbar.back')}
              title={t('toolbar.back')}
              className="btn-ghost w-7 h-7 disabled:opacity-35"
            >
              <ArrowLeft className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              disabled={!activeTab?.canGoForward}
              onClick={() => {
                if (activeTabId) void api.tabs.goForward(activeTabId);
              }}
              aria-label={t('toolbar.forward')}
              title={t('toolbar.forward')}
              className="btn-ghost w-7 h-7 disabled:opacity-35"
            >
              <ArrowRight className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={(e) => {
                if (!activeTabId) return;
                if (activeTab?.isLoading) void api.tabs.stop(activeTabId);
                else void api.tabs.reload(activeTabId, e.shiftKey || e.ctrlKey || e.metaKey);
              }}
              aria-label={activeTab?.isLoading ? t('toolbar.stop') : t('toolbar.reload')}
              title={activeTab?.isLoading ? t('toolbar.stop') : t('toolbar.reload')}
              className="btn-ghost w-7 h-7"
            >
              {activeTab?.isLoading ? (
                <X className="w-3.5 h-3.5" />
              ) : (
                <RotateCw className="w-3.5 h-3.5" />
              )}
            </button>
          </div>
        )}

        <div
          className={`flex items-center gap-1 ${
            verticalTabsCollapsed ? 'w-full flex-col justify-center gap-1.5' : 'shrink-0'
          }`}
        >
          {!verticalTabsCollapsed && (
            <button
              type="button"
              onClick={() =>
                void api.settings.update({ tabLayout: 'horizontal', chromeStyle: 'island' })
              }
              aria-label={t('controlCenter.switchToTopGlass')}
              title={t('controlCenter.switchToTopGlass')}
              className="h-7 px-2 rounded-lg border border-chrome bg-chrome-surface/75 hover:bg-chrome-elevated hover:border-chrome-strong text-[11px] font-medium text-chrome-muted hover:text-chrome inline-flex items-center gap-1 transition-[background-color,border-color,color,transform] active:scale-[0.97]"
            >
              <LayoutGrid className="w-3 h-3 shrink-0" />
              {widthPx >= 248 && <span>{t('controlCenter.layoutTopGlass')}</span>}
            </button>
          )}
          <button
            type="button"
            title={verticalTabsCollapsed ? t('tabs.expandVertical') : t('tabs.collapseVertical')}
            aria-label={
              verticalTabsCollapsed ? t('tabs.expandVertical') : t('tabs.collapseVertical')
            }
            aria-expanded={!verticalTabsCollapsed}
            onClick={() => {
              userToggledRef.current = true;
              setVerticalTabsCollapsed(!verticalTabsCollapsed);
            }}
            className="btn-ghost w-7 h-7 shrink-0"
          >
            {verticalTabsCollapsed ? (
              <PanelLeftOpen className="w-4 h-4" />
            ) : (
              <PanelLeftClose className="w-4 h-4" />
            )}
          </button>
          {verticalTabsCollapsed && (
            <button
              type="button"
              data-tab-search-trigger="true"
              aria-label={t('tabs.searchTabs')}
              aria-expanded={activePopover === 'tab-search'}
              title={`${t('tabs.searchTabs')} (Ctrl+Shift+A)`}
              onClick={() =>
                setActivePopover(activePopover === 'tab-search' ? 'none' : 'tab-search')
              }
              className={`btn-ghost w-7 h-7 shrink-0 ${
                activePopover === 'tab-search' ? 'bg-accent-soft text-accent' : ''
              }`}
            >
              <Search className="w-3.5 h-3.5" />
            </button>
          )}
          {verticalTabsCollapsed && isPrivateMode && (
            <PrivateModeBadge variant="compact" align="start" />
          )}
        </div>
      </div>

      {/* Workspace Pill & Tab Filter */}
      {!verticalTabsCollapsed && (
        <div className={`${isNarrowWidth ? 'px-2' : 'px-2.5'} pt-2 space-y-2 relative z-30`}>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              aria-label={t('workspace.title')}
              title={t('workspace.title')}
              aria-expanded={activePopover === 'workspace'}
              data-popover-trigger="workspace"
              onClick={() => setActivePopover(activePopover === 'workspace' ? 'none' : 'workspace')}
              className={`surface-specular flex items-center gap-2 flex-1 min-w-0 h-7 px-2.5 rounded-xl border text-[11.5px] font-semibold transition-[background-color,border-color,color,transform] active:scale-[0.985] ${
                activePopover === 'workspace'
                  ? 'bg-accent-soft border-accent text-accent'
                  : 'bg-chrome-surface/75 border-chrome hover:border-chrome-strong hover:bg-chrome-elevated text-chrome'
              }`}
            >
              <span
                className="w-2 h-2 rounded-full shrink-0 shadow-sm"
                style={{
                  backgroundColor: activeWorkspace
                    ? normalizeHexColor(activeWorkspace.accentOverride) ??
                      getGroupColorHex(activeWorkspace.color)
                    : '#6366f1',
                }}
              />
              <span className="truncate flex-1 text-left">
                {getLocalizedWorkspaceName(activeWorkspace, t)}
              </span>
              <ChevronDown className="w-3 h-3 text-chrome-muted shrink-0" />
            </button>
            {isPrivateMode && <PrivateModeBadge align="start" />}
          </div>
          <div className="flex items-center gap-1.5 h-7 px-2.5 rounded-xl bg-chrome-input/80 border border-chrome focus-within:border-accent focus-within:bg-chrome-surface focus-within:shadow-[0_0_0_2px_var(--aether-accent-ring)] transition-[border-color,background-color,box-shadow]">
            <button
              type="button"
              data-tab-search-trigger="true"
              aria-label={t('tabs.searchTabs')}
              aria-expanded={activePopover === 'tab-search'}
              title={`${t('tabs.searchTabs')} (Ctrl+Shift+A)`}
              onClick={() =>
                setActivePopover(activePopover === 'tab-search' ? 'none' : 'tab-search')
              }
              className="p-0.5 -ml-0.5 rounded text-chrome-muted hover:text-chrome shrink-0"
            >
              <Search className="w-3 h-3" />
            </button>
            <input
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              placeholder={t('tabs.filterTabs')}
              aria-label={t('tabs.filterTabs')}
              className="w-full bg-transparent text-[11.5px] text-chrome outline-none placeholder:text-chrome-muted"
            />
            {filter && (
              <button
                type="button"
                aria-label={t('common.clear')}
                title={t('common.clear')}
                onClick={() => setFilter('')}
                className="p-0.5 rounded text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0"
              >
                <X className="w-3 h-3" />
              </button>
            )}
          </div>
        </div>
      )}

      {/* Scrollable Tabs & Arc-Style Pinned Favorites Grid */}
      <div
        ref={listRef}
        className={`relative flex-1 overflow-y-auto py-2.5 space-y-1.5 rounded-lg transition-colors ${
          verticalTabsCollapsed ? 'px-1' : 'px-2'
        } ${
          externalDropPreview.active
            ? 'ring-2 ring-inset ring-accent bg-accent-soft/50'
            : ''
        }`}
      >
        {externalDropPreview.active && (
          <div
            aria-hidden="true"
            className="pointer-events-none absolute left-2 right-2 h-0.5 bg-accent rounded-full shadow-[0_0_8px_var(--aether-accent)] z-40"
            style={{
              top: `calc(${Math.max(0.02, Math.min(0.98, externalDropPreview.ratio ?? 0.5)) * 100}%)`,
            }}
          />
        )}
        {filter.trim() && filteredTabs.length === 0 && (
          <div className="px-2 py-6 text-center text-[11px] text-chrome-muted">
            {t('tabs.noFilterMatches')}
          </div>
        )}
        {settings.autoTabIslands && ungroupedDomains.length > 0 && !verticalTabsCollapsed && (
          <div className="flex justify-end px-1">
            <button
              type="button"
              onClick={regroupAllIslands}
              className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[10px] font-medium text-accent hover:bg-accent-soft transition-colors"
            >
              <Layers className="w-3 h-3" />
              <span>{t('islands.regroupAll')}</span>
            </button>
          </div>
        )}

        <div
          role="tablist"
          aria-orientation="vertical"
          onKeyDown={(e) => {
            if (
              e.key !== 'ArrowUp' &&
              e.key !== 'ArrowDown' &&
              e.key !== 'Home' &&
              e.key !== 'End'
            ) {
              return;
            }
            const container = listRef.current;
            if (!container) return;
            const els = Array.from(container.querySelectorAll<HTMLElement>('[role="tab"]'));
            if (els.length === 0) return;
            const current = (e.target as HTMLElement | null)?.closest<HTMLElement>('[role="tab"]');
            const idx = current ? els.indexOf(current) : -1;
            if (idx === -1) return;
            e.preventDefault();
            let nextIdx = idx;
            if (e.key === 'ArrowDown') nextIdx = (idx + 1) % els.length;
            else if (e.key === 'ArrowUp') nextIdx = (idx - 1 + els.length) % els.length;
            else if (e.key === 'Home') nextIdx = 0;
            else if (e.key === 'End') nextIdx = els.length - 1;
            els[nextIdx]?.focus();
          }}
          className="space-y-1.5"
        >
        {pinnedTabs.length > 0 && (
          <div
            className={
              verticalTabsCollapsed
                ? 'space-y-1.5 pb-2 border-b border-chrome'
                : `grid grid-cols-4 pb-2.5 mb-1 border-b border-chrome ${isNarrowWidth ? 'gap-1' : 'gap-1.5'}`
            }
          >
            {pinnedTabs.map((tab) => (
              <TabItem
                key={tab.id}
                tab={tab}
                isActive={tab.id === activeTabId}
                isSelected={selectedSet.has(tab.id)}
                tabIndex={tab.id === focusableTabId ? 0 : -1}
                isInSplit={
                  splitView.enabled &&
                  (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
                }
                variant="vertical"
                collapsed={verticalTabsCollapsed}
                favoriteTile={!verticalTabsCollapsed}
                reducedMotion={ecoReducedMotion}
                onActivate={handleActivate}
                onMultiSelect={handleMultiSelect}
                onClose={handleClose}
                onToggleMute={handleToggleMute}
                onContextMenu={handleContextMenu}
                onPointerDownTab={handleTabPointerDown}
                isDragging={dragState?.tabId === tab.id}
                isDetaching={dragState?.tabId === tab.id && dragState.isDetaching}
                dragStyle={getTabDragTransformStyle(
                  dragState,
                  tab.id,
                  true,
                  'vertical',
                  pinnedIds
                )}
                dropIndicator={
                  dragState && !dragState.isDetaching && dragState.dropTarget?.targetTabId === tab.id
                    ? dragState.dropTarget.placeAfter
                      ? 'after'
                      : 'before'
                    : null
                }
                onHoverStart={handleHoverStart}
                onHoverEnd={handleHoverEnd}
              />
            ))}
          </div>
        )}

        {/* Ordered Groups, Single Ungrouped Tabs, and Auto Tab Islands */}
        {verticalUnpinnedEntries.map((entry) => {
          if (entry.kind === 'group') {
            const group = entry.group;
            const groupTabs = entry.tabs;
            const isGroupCollapsed = entry.collapsed;
            const hex = getGroupColorHex(group.color);
            const firstGroupTabId = !isGroupCollapsed ? groupTabs[0]?.id : undefined;
            const groupHeaderDragStyle =
              dragState &&
              !dragState.tab.isPinned &&
              !dragState.isDetaching &&
              firstGroupTabId &&
              dragState.tabId !== firstGroupTabId
                ? getTabDragTransformStyle(
                    dragState,
                    firstGroupTabId,
                    false,
                    'vertical',
                    visibleUnpinnedIds
                  )
                : undefined;

            return (
              <div key={entry.key} className="space-y-1">
                {verticalTabsCollapsed ? (
                  <button
                    type="button"
                    title={`${group.name} (${entry.totalCount})`}
                    aria-label={`${group.name} (${entry.totalCount})`}
                    aria-expanded={!isGroupCollapsed}
                    style={groupHeaderDragStyle}
                    onClick={() => api.groups.update(group.id, { collapsed: !group.collapsed })}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      e.stopPropagation();
                      setTabContextMenu(null);
                      setGroupContextMenu({ group, x: e.clientX, y: e.clientY });
                    }}
                    className="flex items-center justify-center gap-0.5 w-9 h-7 mx-auto rounded-lg hover:bg-chrome-hover transition-colors"
                  >
                    <span
                      className="w-2.5 h-2.5 rounded-full shrink-0"
                      style={{ backgroundColor: hex }}
                    />
                    <span className="text-[9px] font-bold text-chrome-muted tabular-nums">
                      {entry.totalCount}
                    </span>
                  </button>
                ) : (
                  <button
                    type="button"
                    aria-expanded={!isGroupCollapsed}
                    style={groupHeaderDragStyle}
                    onClick={() => api.groups.update(group.id, { collapsed: !group.collapsed })}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      e.stopPropagation();
                      setTabContextMenu(null);
                      setGroupContextMenu({ group, x: e.clientX, y: e.clientY });
                    }}
                    className="flex items-center gap-1.5 w-full px-2 py-1 rounded-lg text-[11px] font-semibold text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
                  >
                    {isGroupCollapsed ? (
                      <ChevronRight className="w-3 h-3" />
                    ) : (
                      <ChevronDown className="w-3 h-3" />
                    )}
                    <span className="w-2 h-2 rounded-full shrink-0" style={{ backgroundColor: hex }} />
                    <span className="truncate flex-1 text-left">{group.name}</span>
                    <span className="text-[10px] tabular-nums">{entry.totalCount}</span>
                  </button>
                )}
                {!isGroupCollapsed &&
                  groupTabs.map((tab) => (
                    <TabItem
                      key={tab.id}
                      tab={tab}
                      isActive={tab.id === activeTabId}
                      isSelected={selectedSet.has(tab.id)}
                      tabIndex={tab.id === focusableTabId ? 0 : -1}
                      isInSplit={
                        splitView.enabled &&
                        (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
                      }
                      variant="vertical"
                      collapsed={verticalTabsCollapsed}
                      reducedMotion={ecoReducedMotion}
                      groupColorHex={hex}
                      onActivate={handleActivate}
                      onMultiSelect={handleMultiSelect}
                      onClose={handleClose}
                      onToggleMute={handleToggleMute}
                      onContextMenu={handleContextMenu}
                      onPointerDownTab={handleTabPointerDown}
                      isDragging={dragState?.tabId === tab.id}
                      isDetaching={dragState?.tabId === tab.id && dragState.isDetaching}
                      dragStyle={
                        getTabDragTransformStyle(
                          dragState,
                          tab.id,
                          false,
                          'vertical',
                          visibleUnpinnedIds
                        ) ?? VERTICAL_ROW_CONTAINMENT
                      }
                      dropIndicator={
                        dragState &&
                        !dragState.isDetaching &&
                        dragState.dropTarget?.targetTabId === tab.id
                          ? dragState.dropTarget.placeAfter
                            ? 'after'
                            : 'before'
                          : null
                      }
                      onHoverStart={handleHoverStart}
                      onHoverEnd={handleHoverEnd}
                    />
                  ))}
              </div>
            );
          }

          if (entry.kind === 'single') {
            const tab = entry.tab;
            return (
              <TabItem
                key={tab.id}
                tab={tab}
                isActive={tab.id === activeTabId}
                isSelected={selectedSet.has(tab.id)}
                tabIndex={tab.id === focusableTabId ? 0 : -1}
                isInSplit={
                  splitView.enabled &&
                  (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
                }
                variant="vertical"
                collapsed={verticalTabsCollapsed}
                reducedMotion={ecoReducedMotion}
                onActivate={handleActivate}
                onMultiSelect={handleMultiSelect}
                onClose={handleClose}
                onToggleMute={handleToggleMute}
                onContextMenu={handleContextMenu}
                onPointerDownTab={handleTabPointerDown}
                isDragging={dragState?.tabId === tab.id}
                isDetaching={dragState?.tabId === tab.id && dragState.isDetaching}
                dragStyle={
                  getTabDragTransformStyle(
                    dragState,
                    tab.id,
                    false,
                    'vertical',
                    visibleUnpinnedIds
                  ) ?? VERTICAL_ROW_CONTAINMENT
                }
                dropIndicator={
                  dragState && !dragState.isDetaching && dragState.dropTarget?.targetTabId === tab.id
                    ? dragState.dropTarget.placeAfter
                      ? 'after'
                      : 'before'
                    : null
                }
                onHoverStart={handleHoverStart}
                onHoverEnd={handleHoverEnd}
              />
            );
          }

          const hasActive = entry.tabs.some((x) => x.id === activeTabId);
          const isCollapsed = Boolean(collapsedDomains[entry.islandKey]) && !hasActive;
          const shortLabel = entry.islandKey.split('.')[0] || entry.islandKey;
          const firstIslandTabId = !isCollapsed || verticalTabsCollapsed ? entry.tabs[0]?.id : undefined;
          const islandHeaderDragStyle =
            dragState &&
            !dragState.tab.isPinned &&
            !dragState.isDetaching &&
            firstIslandTabId &&
            dragState.tabId !== firstIslandTabId
              ? getTabDragTransformStyle(
                  dragState,
                  firstIslandTabId,
                  false,
                  'vertical',
                  visibleUnpinnedIds
                )
              : undefined;

          return (
            <div
              key={entry.key}
              className={`space-y-1 rounded-xl border ${
                verticalTabsCollapsed ? 'p-0.5' : 'p-1'
              }`}
              style={{
                backgroundColor: `${entry.colorHex}0d`,
                borderColor: `${entry.colorHex}45`,
              }}
            >
              {!verticalTabsCollapsed && (
                <div
                  className="flex items-center gap-1 px-1.5 py-0.5"
                  style={islandHeaderDragStyle}
                >
                  <button
                    type="button"
                    aria-expanded={!isCollapsed}
                    title={`${isCollapsed ? t('islands.expand') : t('islands.collapse')}: ${entry.islandKey} (${entry.tabs.length})`}
                    onClick={() => toggleIslandCollapsed(entry.islandKey)}
                    className="flex items-center gap-1.5 flex-1 min-w-0 text-left text-[11px] font-semibold text-chrome hover:text-accent"
                  >
                    {isCollapsed ? (
                      <ChevronRight className="w-3 h-3 text-chrome-muted shrink-0" />
                    ) : (
                      <ChevronDown className="w-3 h-3 text-chrome-muted shrink-0" />
                    )}
                    <span
                      className="w-2 h-2 rounded-full shrink-0"
                      style={{ backgroundColor: entry.colorHex }}
                    />
                    <span className="truncate capitalize">{shortLabel}</span>
                    <span className="text-[10px] text-chrome-muted tabular-nums shrink-0">
                      {entry.tabs.length}
                    </span>
                  </button>
                  <button
                    type="button"
                    aria-label={t('islands.ungroup')}
                    title={t('islands.ungroup')}
                    onClick={(e) => {
                      e.stopPropagation();
                      ungroupIslandDomain(entry.islandKey);
                    }}
                    className="p-0.5 rounded text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0"
                  >
                    <X className="w-3 h-3" />
                  </button>
                </div>
              )}

              {(!isCollapsed || verticalTabsCollapsed) &&
                entry.tabs.map((tab) => (
                  <TabItem
                    key={tab.id}
                    tab={tab}
                    isActive={tab.id === activeTabId}
                    isSelected={selectedSet.has(tab.id)}
                    tabIndex={tab.id === focusableTabId ? 0 : -1}
                    isInSplit={
                      splitView.enabled &&
                      (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
                    }
                    variant="vertical"
                    collapsed={verticalTabsCollapsed}
                    reducedMotion={ecoReducedMotion}
                    islandColorHex={entry.colorHex}
                    onActivate={handleActivate}
                    onMultiSelect={handleMultiSelect}
                    onClose={handleClose}
                    onToggleMute={handleToggleMute}
                    onContextMenu={handleContextMenu}
                    onPointerDownTab={handleTabPointerDown}
                    isDragging={dragState?.tabId === tab.id}
                    isDetaching={dragState?.tabId === tab.id && dragState.isDetaching}
                    dragStyle={
                      getTabDragTransformStyle(
                        dragState,
                        tab.id,
                        false,
                        'vertical',
                        visibleUnpinnedIds
                      ) ?? VERTICAL_ROW_CONTAINMENT
                    }
                    dropIndicator={
                      dragState &&
                      !dragState.isDetaching &&
                      dragState.dropTarget?.targetTabId === tab.id
                        ? dragState.dropTarget.placeAfter
                          ? 'after'
                          : 'before'
                        : null
                    }
                    onHoverStart={handleHoverStart}
                    onHoverEnd={handleHoverEnd}
                  />
                ))}
            </div>
          );
        })}
        </div>

        {/* New Tab Row */}
        <button
          type="button"
          onClick={async () => {
            await api.tabs.create({ activate: true });
            focusOmnibox();
          }}
          className={`flex items-center gap-2.5 h-9 rounded-xl text-[12px] text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-colors ${
            verticalTabsCollapsed ? 'justify-center w-9 mx-auto' : 'w-full px-2.5'
          }`}
          title={`${t('tabs.newTab')} (Ctrl+T)`}
        >
          <Plus className="w-4 h-4 shrink-0" />
          {!verticalTabsCollapsed && <span>{t('tabs.newTab')}</span>}
        </button>
      </div>

      {/* Live Now Playing Mini-Card & Quick Action Row */}
      {nowPlayingTab && (
        <div
          className={`border-t border-chrome ${
            verticalTabsCollapsed ? 'px-1.5 py-1.5 flex justify-center' : 'px-2 py-1.5'
          }`}
        >
          {verticalTabsCollapsed ? (
            <button
              type="button"
              aria-label={t('media.title')}
              aria-expanded={activePopover === 'media'}
              title={`${nowPlayingTab.title || nowPlayingTab.url} — ${t('media.title')}`}
              onClick={() => setActivePopover(activePopover === 'media' ? 'none' : 'media')}
              className="btn-ghost w-9 h-8 bg-accent-soft text-accent"
            >
              <Headphones className="w-4 h-4" />
            </button>
          ) : (
            <div className="surface-specular flex items-center gap-2 p-2 rounded-xl bg-chrome-bg/90 border border-chrome">
              <button
                type="button"
                onClick={() => handleActivate(nowPlayingTab.id)}
                className="flex items-center gap-2 flex-1 min-w-0 text-left"
              >
                <span className="w-7 h-7 rounded-lg bg-chrome-surface border border-chrome flex items-center justify-center shrink-0">
                  <SiteFavicon
                    src={nowPlayingTab.favicon}
                    className="w-3.5 h-3.5 rounded-sm object-contain"
                    fallback={<Globe className="w-3.5 h-3.5 text-accent" />}
                  />
                </span>
                <div className="min-w-0 flex-1">
                  <div className="text-[11px] font-semibold text-chrome truncate">
                    {nowPlayingTab.title || nowPlayingTab.url}
                  </div>
                  <div className="text-[10px] text-chrome-muted truncate">
                    {nowPlayingTab.mediaPaused
                      ? t('controlCenter.mediaPaused')
                      : t('controlCenter.mediaPlaying')}{' '}
                    · {getHostname(nowPlayingTab.url)}
                  </div>
                </div>
              </button>
              <div className="flex items-center gap-0.5 shrink-0">
                <button
                  type="button"
                  aria-label={nowPlayingTab.mediaPaused ? t('media.play') : t('media.pause')}
                  title={nowPlayingTab.mediaPaused ? t('media.play') : t('media.pause')}
                  onClick={() =>
                    void api.media
                      .control(nowPlayingTab.id, nowPlayingTab.mediaPaused ? 'play' : 'pause')
                      .catch(() => showToast(t('common.actionFailed'), 'error'))
                  }
                  className="btn-ghost w-7 h-7 bg-accent-soft text-accent"
                >
                  {nowPlayingTab.mediaPaused ? (
                    <Play className="w-3.5 h-3.5" />
                  ) : (
                    <Pause className="w-3.5 h-3.5" />
                  )}
                </button>
                <button
                  type="button"
                  aria-label={nowPlayingTab.isMuted ? t('media.unmute') : t('media.mute')}
                  title={nowPlayingTab.isMuted ? t('media.unmute') : t('media.mute')}
                  onClick={() => void handleToggleMute(nowPlayingTab.id)}
                  className="btn-ghost w-7 h-7"
                >
                  {nowPlayingTab.isMuted ? (
                    <VolumeX className="w-3.5 h-3.5 text-[var(--aether-danger-fg)]" />
                  ) : (
                    <Volume2 className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />
                  )}
                </button>
              </div>
            </div>
          )}
        </div>
      )}

      {!verticalTabsCollapsed && (
        <div className="px-2 py-1.5 border-t border-chrome grid grid-cols-4 gap-1">
          <button
            type="button"
            aria-pressed={splitView.enabled}
            aria-label={t('controlCenter.quickSplit')}
            title={t('controlCenter.quickSplit')}
            onClick={() => {
              if (splitView.enabled) void api.splitView.disable();
              else void api.splitView.enable();
            }}
            className={`inline-flex items-center justify-center gap-1 h-7 px-1 rounded-lg border text-[10.5px] font-semibold transition-[background-color,border-color,color,transform] active:scale-[0.97] ${
              splitView.enabled
                ? 'bg-accent-soft border-accent text-accent'
                : 'bg-chrome-bg/85 border-chrome text-chrome-secondary hover:text-chrome hover:border-chrome-strong'
            }`}
          >
            <Columns2 className="w-3 h-3 shrink-0" />
            <span className={isCompactQuickRow ? 'sr-only' : 'truncate'}>
              {t('controlCenter.quickSplit')}
            </span>
          </button>
          <button
            type="button"
            aria-pressed={sidebarPanel === 'ai'}
            aria-label={t('controlCenter.quickAi')}
            title={t('controlCenter.quickAi')}
            onClick={() => setSidebarPanel(sidebarPanel === 'ai' ? 'none' : 'ai')}
            className={`inline-flex items-center justify-center gap-1 h-7 px-1 rounded-lg border text-[10.5px] font-semibold transition-[background-color,border-color,color,transform] active:scale-[0.97] ${
              sidebarPanel === 'ai'
                ? 'bg-accent-soft border-accent text-accent'
                : 'bg-chrome-bg/85 border-chrome text-chrome-secondary hover:text-chrome hover:border-chrome-strong'
            }`}
          >
            <Sparkles className="w-3 h-3 shrink-0" />
            <span className={isCompactQuickRow ? 'sr-only' : 'truncate'}>
              {t('controlCenter.quickAi')}
            </span>
          </button>
          <button
            type="button"
            disabled={!activeTab || isInternalUrl(activeTab.url)}
            aria-pressed={readerContent !== null}
            aria-label={t('controlCenter.quickReader')}
            title={t('controlCenter.quickReader')}
            onClick={() => void toggleReaderMode()}
            className={`inline-flex items-center justify-center gap-1 h-7 px-1 rounded-lg border text-[10.5px] font-semibold transition-[background-color,border-color,color,transform] active:scale-[0.97] disabled:opacity-40 disabled:cursor-not-allowed ${
              readerContent !== null
                ? 'bg-accent-soft border-accent text-accent'
                : 'bg-chrome-bg/85 border-chrome text-chrome-secondary hover:text-chrome hover:border-chrome-strong'
            }`}
          >
            <BookOpen className="w-3 h-3 shrink-0" />
            <span className={isCompactQuickRow ? 'sr-only' : 'truncate'}>
              {t('controlCenter.quickReader')}
            </span>
          </button>
          <button
            type="button"
            aria-pressed={zenMode}
            aria-label={t('controlCenter.quickZen')}
            title={t('controlCenter.quickZen')}
            onClick={() => setZenMode(!zenMode)}
            className={`inline-flex items-center justify-center gap-1 h-7 px-1 rounded-lg border text-[10.5px] font-semibold transition-[background-color,border-color,color,transform] active:scale-[0.97] ${
              zenMode
                ? 'bg-accent-soft border-accent text-accent'
                : 'bg-chrome-bg/85 border-chrome text-chrome-secondary hover:text-chrome hover:border-chrome-strong'
            }`}
          >
            <Maximize2 className="w-3 h-3 shrink-0" />
            <span className={isCompactQuickRow ? 'sr-only' : 'truncate'}>
              {t('controlCenter.quickZen')}
            </span>
          </button>
        </div>
      )}

      {/* Tactile Bottom Workspace Switcher Dock */}
      <div
        aria-label={t('shell.workspaceDock')}
        className={`border-t border-chrome bg-chrome-bg/50 ${
          verticalTabsCollapsed ? 'px-1.5 py-2 flex flex-col items-center gap-1.5' : 'px-2 py-2 space-y-1.5'
        }`}
      >
        {!verticalTabsCollapsed && (
          <div className="flex items-center justify-between px-1">
            <span className="text-[10px] font-semibold uppercase tracking-wider text-chrome-muted">
              {t('shell.workspaceDock')}
            </span>
            <button
              type="button"
              aria-label={t('workspace.title')}
              title={t('workspace.title')}
              onClick={() => setActivePopover(activePopover === 'workspace' ? 'none' : 'workspace')}
              className="p-0.5 rounded text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
            >
              <Plus className="w-3 h-3" />
            </button>
          </div>
        )}
        <div
          className={
            verticalTabsCollapsed
              ? 'flex flex-col items-center gap-1.5 w-full max-h-[168px] overflow-y-auto no-scrollbar py-0.5'
              : 'grid grid-cols-4 gap-1'
          }
        >
          {workspaces.map((ws) => {
            const wsHex = normalizeHexColor(ws.accentOverride) ?? getGroupColorHex(ws.color);
            const isActiveWs = ws.id === activeWorkspaceId;
            const wsName = getLocalizedWorkspaceName(ws, t);
            const wsCount = workspaceTabCounts.get(ws.id) ?? 0;
            return (
              <button
                key={ws.id}
                type="button"
                aria-label={`${wsName} (${wsCount})`}
                aria-pressed={isActiveWs}
                title={`${wsName} (${wsCount})`}
                onClick={() => {
                  if (!isActiveWs) void api.workspaces.switch(ws.id);
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  setActivePopover('workspace');
                }}
                style={
                  isActiveWs
                    ? {
                        borderColor: wsHex,
                        backgroundColor: `${wsHex}22`,
                        boxShadow: `0 0 0 1px ${wsHex}55`,
                      }
                    : undefined
                }
                className={`relative flex items-center justify-center rounded-xl border transition-[background-color,border-color,color,transform] active:scale-[0.97] shrink-0 ${
                  verticalTabsCollapsed
                    ? 'w-9 h-8 gap-0.5'
                    : isNarrowWidth
                      ? 'h-8 px-1 gap-0.5'
                      : 'h-8 px-1.5 gap-1'
                } ${
                  isActiveWs
                    ? 'text-chrome font-semibold'
                    : 'bg-chrome-surface/70 border-chrome text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
                }`}
              >
                <span
                  className={`${verticalTabsCollapsed ? 'w-1.5 h-1.5' : 'w-2 h-2'} rounded-full shrink-0`}
                  style={{ backgroundColor: wsHex }}
                />
                <span className="text-chrome-secondary shrink-0">
                  {renderWorkspaceIcon(ws.icon)}
                </span>
                {wsCount > 0 && !verticalTabsCollapsed && (
                  <span className="text-[9.5px] tabular-nums text-chrome-muted">
                    {wsCount}
                  </span>
                )}
              </button>
            );
          })}
        </div>
      </div>

      {/* Clean Bottom Utility Bar (Sleep Idle, Downloads, Performance, Settings) */}
      <div className="px-2 py-2 border-t border-chrome flex items-center justify-between gap-1">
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
          aria-label={t('tabs.sleepIdle')}
          title={t('eco.hibernateNow')}
          className={`btn-ghost h-8 gap-1.5 text-[11px] shrink-0 ${
            verticalTabsCollapsed ? 'w-9 mx-auto' : isNarrowWidth ? 'w-7 px-0' : 'px-2 min-w-0'
          }`}
        >
          <Moon className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0" />
          {!verticalTabsCollapsed && (
            <span className={isNarrowWidth ? 'sr-only' : 'truncate'}>
              {hibernatedCount > 0 ? `${t('tabs.sleepIdle')} (${hibernatedCount})` : t('tabs.sleepIdle')}
            </span>
          )}
        </button>

        {!verticalTabsCollapsed && (
          <div className="flex items-center gap-0.5 shrink-0">
            <button
              type="button"
              data-control-center-anchor="vertical"
              aria-label={`${t('controlCenter.title')} (${t('toolbar.verticalTabs')})`}
              aria-expanded={activePopover === 'control-center'}
              title={t('controlCenter.title')}
              onClick={() => {
                if (activePopover !== 'control-center') setControlCenterAnchorSource('vertical');
                setActivePopover(activePopover === 'control-center' ? 'none' : 'control-center');
              }}
              className={`btn-ghost w-7 h-7 ${
                activePopover === 'control-center' ? 'bg-accent-soft text-accent' : ''
              }`}
            >
              <SlidersHorizontal className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              aria-label={t('menu.downloads')}
              title={t('menu.downloads')}
              onClick={() => openInternalPage('downloads')}
              className="btn-ghost w-7 h-7"
            >
              <Download className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              aria-label={t('menu.performance')}
              title={t('menu.performance')}
              onClick={() => openInternalPage('performance')}
              className="btn-ghost w-7 h-7"
            >
              <Activity className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              aria-label={t('menu.settings')}
              title={t('menu.settings')}
              onClick={() => openInternalPage('settings')}
              className="btn-ghost w-7 h-7"
            >
              <Settings className="w-3.5 h-3.5" />
            </button>
          </div>
        )}
      </div>

      {/* Drag-to-resize handle on right edge when expanded */}
      {!verticalTabsCollapsed && (
        <div
          role="separator"
          tabIndex={0}
          aria-orientation="vertical"
          aria-label={t('split.dragToResize')}
          aria-valuenow={widthPx}
          aria-valuemin={MIN_VERTICAL_WIDTH}
          aria-valuemax={MAX_VERTICAL_WIDTH}
          onKeyDown={(e) => {
            let nextWidth: number | null = null;
            if (e.key === 'ArrowLeft') nextWidth = Math.max(MIN_VERTICAL_WIDTH, widthPx - 12);
            else if (e.key === 'ArrowRight') nextWidth = Math.min(MAX_VERTICAL_WIDTH, widthPx + 12);
            else if (e.key === 'Home') nextWidth = MIN_VERTICAL_WIDTH;
            else if (e.key === 'End') nextWidth = MAX_VERTICAL_WIDTH;
            if (nextWidth === null) return;
            e.preventDefault();
            setWidthPx(nextWidth);
            try {
              localStorage.setItem(VERTICAL_WIDTH_KEY, String(nextWidth));
            } catch {
              // ignore
            }
            window.dispatchEvent(new CustomEvent('aether:sync-insets'));
            invalidateCutouts?.();
          }}
          onDoubleClick={() => {
            setWidthPx(DEFAULT_VERTICAL_WIDTH);
            try {
              localStorage.setItem(VERTICAL_WIDTH_KEY, String(DEFAULT_VERTICAL_WIDTH));
            } catch {
              // ignore
            }
            window.dispatchEvent(new CustomEvent('aether:sync-insets'));
            invalidateCutouts?.();
          }}
          onPointerDown={handleResizePointerDown}
          className={`absolute top-2 bottom-2 -right-[3px] w-[6px] rounded-full cursor-col-resize z-20 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:bg-accent/65 ${
            isResizing ? 'bg-accent/65' : 'hover:bg-accent/40'
          }`}
        />
      )}

      {hoveredTab && hoverInfo && !dragState && (
        <TabHoverCard
          tab={hoveredTab}
          anchorRect={hoverInfo.rect}
          orientation="vertical"
          workspace={workspaces.find((w) => w.id === hoveredTab.workspaceId) ?? null}
          isInSplit={
            splitView.enabled &&
            (splitView.leftTabId === hoveredTab.id ||
              splitView.rightTabId === hoveredTab.id)
          }
        />
      )}

      {dragState?.isDetaching && (
        <TabDragGhost
          tab={dragState.tab}
          clientX={dragState.clientX}
          clientY={dragState.clientY}
          isDetaching={dragState.isDetaching}
        />
      )}

      <TabGroupContextMenu
        state={groupContextMenu}
        onClose={() => setGroupContextMenu(null)}
      />
    </aside>
  );
});

VerticalTabBar.displayName = 'VerticalTabBar';
