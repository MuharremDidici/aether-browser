import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  Camera,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronsRight,
  Clock,
  Columns2,
  Copy,
  Download,
  Globe,
  GlobeLock,
  Headphones,
  Layers,
  Leaf,
  Minus,
  Moon,
  MoreHorizontal,
  PanelLeft,
  Plus,
  RotateCw,
  Search,
  Shield,
  SlidersHorizontal,
  Sparkles,
  Square,
  Sun,
  X,
} from 'lucide-react';
import type { HistoryEntry, Tab, TabGroup } from '@shared/types';
import {
  useApi,
  useOmniboxOverlay,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
  useTunnel,
  useWindowState,
} from '../store/useBrowserStore';
import {
  getIslandColor,
  getTabIslandKey,
  useTabIslands,
} from '../store/tabIslands';
import { startWindowDrag } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { getTabDragTransformStyle, useTabDrag } from '../hooks/useTabDrag';
import { useWindowDragHandle } from '../hooks/useWindowDragHandle';
import { getContrastTextColor, getGroupColorHex, normalizeHexColor, resolveThemePolarity } from '../utils/theme';
import { isSafeChromeImageSrc } from '../utils/format';
import { AnchoredPopover } from './AnchoredPopover';
import { Omnibox } from './Omnibox';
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
import {
  DownloadsBadgeButton,
  EcoStatusButton,
  FocusTimerPill,
  NavButton,
  OverflowItem,
  renderWorkspaceIcon,
  TunnelStatusButton,
} from './chrome/ToolbarPrimitives';
import { setControlCenterAnchorSource } from './popovers/usePopoverAnchor';

export const UnifiedIslandBar: React.FC = React.memo(() => {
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
  } = useTabsCore();
  const { windowState } = useWindowState();
  const {
    sidebarPanel,
    setSidebarPanel,
    toggleSidebarPanel,
    activePopover,
    setActivePopover,
    tabContextMenu,
    setTabContextMenu,
    focusOmnibox,
    closeAllOverlays,
    registerDismissHandler,
    glassDrawerOpen,
    setGlassDrawerOpen,
  } = useOverlayCore();
  const { omniboxDropdownOpen } = useOmniboxOverlay();
  const selectedTabIds = useSelectedTabIds();
  const { t } = useI18n();

  const tabStripRef = useRef<HTMLDivElement>(null);
  const activeTabIdRef = useRef(activeTabId);
  activeTabIdRef.current = activeTabId;
  const ecoReducedMotion = settings.eco.mode === 'eco' || settings.eco.mode === 'ultra-eco';
  const [scrollState, setScrollState] = useState({ canLeft: false, canRight: false });
  const [hoverInfo, setHoverInfo] = useState<{ tabId: string; rect: DOMRect } | null>(null);
  const [groupContextMenu, setGroupContextMenu] = useState<GroupContextMenuState | null>(null);
  const [externalDropPreview, setExternalDropPreview] = useState<{
    active: boolean;
    ratio?: number;
  }>({ active: false });
  const [navHistoryMenu, setNavHistoryMenu] = useState<'back' | 'forward' | null>(null);
  const [navHistoryItems, setNavHistoryItems] = useState<HistoryEntry[]>([]);
  const [overflowMenuOpen, setOverflowMenuOpen] = useState(false);

  const hoverTimerRef = useRef<number | null>(null);
  const lastHoverClosedAtRef = useRef<number>(0);
  const backBtnRef = useRef<HTMLButtonElement>(null);
  const forwardBtnRef = useRef<HTMLButtonElement>(null);
  const overflowBtnRef = useRef<HTMLButtonElement>(null);
  const longPressTimerRef = useRef<number | null>(null);
  const longPressTriggeredRef = useRef(false);
  const lastWheelWorkspaceSwitchRef = useRef<number>(0);

  const mediaTabCount = useMemo(
    () => tabs.filter((tab) => tab.isAudible || tab.isMuted || tab.mediaPaused).length,
    [tabs]
  );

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

  const clearLongPress = useCallback(() => {
    if (longPressTimerRef.current !== null) {
      window.clearTimeout(longPressTimerRef.current);
      longPressTimerRef.current = null;
    }
  }, []);

  useEffect(
    () => () => {
      clearHoverTimer();
      clearLongPress();
    },
    [clearHoverTimer, clearLongPress]
  );

  useEffect(() => {
    if (!overflowMenuOpen) return;
    const onResize = () => {
      if (window.innerWidth >= 1080) {
        setOverflowMenuOpen(false);
      }
    };
    window.addEventListener('resize', onResize);
    return () => window.removeEventListener('resize', onResize);
  }, [overflowMenuOpen]);

  useEffect(() => {
    if (!registerDismissHandler) return;
    return registerDismissHandler(() => {
      setNavHistoryMenu(null);
      setOverflowMenuOpen(false);
    });
  }, [registerDismissHandler]);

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
    collapsedDomains: collapsedIslands,
    ungroupIslandDomain,
    regroupAllIslands,
    toggleIslandCollapsed,
  } = useTabIslands();

  const workspaceColorHex = activeWorkspace
    ? normalizeHexColor(activeWorkspace.accentOverride) ?? getGroupColorHex(activeWorkspace.color)
    : '#6366f1';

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
    orientation: 'horizontal',
    stripRef: tabStripRef,
    totalWindowTabCount: tabs.length,
    onReorder: handleReorder,
    onDetachToWindow: handleDetachToWindow,
    onStartWindowDrag: startWindowDrag,
    onDragHoverChange: handleDragHoverChange,
  });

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
  }, [
    dragState,
    activePopover,
    tabContextMenu,
    groupContextMenu,
    omniboxDropdownOpen,
    clearHoverTimer,
  ]);

  const handleHoverStart = useCallback(
    (tab: Tab, rect: DOMRect) => {
      if (
        dragState ||
        activePopover !== 'none' ||
        tabContextMenu !== null ||
        groupContextMenu !== null ||
        omniboxDropdownOpen ||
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
    [
      dragState,
      activePopover,
      tabContextMenu,
      groupContextMenu,
      omniboxDropdownOpen,
      clearHoverTimer,
      lastDragEndedAtRef,
    ]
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

  const syncScrollButtons = useCallback(() => {
    const el = tabStripRef.current;
    if (!el) {
      setScrollState((prev) =>
        prev.canLeft || prev.canRight ? { canLeft: false, canRight: false } : prev
      );
      return;
    }
    const canLeft = el.scrollLeft > 4;
    const canRight = el.scrollLeft + el.clientWidth < el.scrollWidth - 4;
    setScrollState((prev) =>
      prev.canLeft === canLeft && prev.canRight === canRight ? prev : { canLeft, canRight }
    );
  }, []);

  useEffect(() => {
    syncScrollButtons();
    const el = tabStripRef.current;
    if (!el) return;
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(syncScrollButtons) : null;
    ro?.observe(el);
    const onScroll = () => {
      syncScrollButtons();
      clearHoverTimer();
      setHoverInfo(null);
    };
    el.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      ro?.disconnect();
      el.removeEventListener('scroll', onScroll);
    };
  }, [syncScrollButtons, clearHoverTimer, workspaceTabs.length]);

  const groupMap = useMemo(() => {
    const map = new Map<string, TabGroup>();
    for (const g of tabGroups) {
      if (g.workspaceId === activeWorkspaceId) map.set(g.id, g);
    }
    return map;
  }, [tabGroups, activeWorkspaceId]);

  const pinnedTabs = useMemo(() => workspaceTabs.filter((tab) => tab.isPinned), [workspaceTabs]);
  const unpinnedTabs = useMemo(() => workspaceTabs.filter((tab) => !tab.isPinned), [workspaceTabs]);
  const pinnedIds = useMemo(() => pinnedTabs.map((tab) => tab.id), [pinnedTabs]);

  const visibleUnpinnedIds = useMemo(() => {
    const ids: string[] = [];
    const ungroupedSet = new Set(ungroupedDomains);
    let i = 0;
    while (i < unpinnedTabs.length) {
      const tab = unpinnedTabs[i];
      if (!tab) break;
      if (tab.groupId && groupMap.has(tab.groupId)) {
        const grp = groupMap.get(tab.groupId)!;
        if (!grp.collapsed) ids.push(tab.id);
        i++;
        continue;
      }
      const islandKey = getTabIslandKey(tab, settings.autoTabIslands, ungroupedSet);
      if (islandKey) {
        let j = i + 1;
        while (j < unpinnedTabs.length) {
          const next = unpinnedTabs[j];
          if (!next) break;
          if (next.groupId && groupMap.has(next.groupId)) break;
          if (getTabIslandKey(next, settings.autoTabIslands, ungroupedSet) !== islandKey) break;
          j++;
        }
        if (j - i >= 2) {
          const islandTabs = unpinnedTabs.slice(i, j);
          const hasActive = islandTabs.some((x) => x.id === activeTabId);
          const isCollapsed = Boolean(collapsedIslands[islandKey]) && !hasActive;
          if (!isCollapsed) {
            for (const it of islandTabs) ids.push(it.id);
          }
          i = j;
          continue;
        }
      }
      ids.push(tab.id);
      i++;
    }
    return ids;
  }, [
    unpinnedTabs,
    groupMap,
    settings.autoTabIslands,
    ungroupedDomains,
    collapsedIslands,
    activeTabId,
  ]);

  const allVisibleTabIds = useMemo(
    () => [...pinnedIds, ...visibleUnpinnedIds],
    [pinnedIds, visibleUnpinnedIds]
  );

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
    const strip = tabStripRef.current;
    if (!strip || !activeTabId) return;
    const activeEl = strip.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]');
    activeEl?.scrollIntoView({
      behavior: ecoReducedMotion ? 'auto' : 'smooth',
      inline: 'nearest',
      block: 'nearest',
    });
  }, [activeTabId, workspaceTabs.length, ecoReducedMotion]);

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

  const selectedSet = useMemo(() => new Set(selectedTabIds), [selectedTabIds]);

  const openNavHistoryMenu = useCallback(
    async (dir: 'back' | 'forward') => {
      setNavHistoryMenu(dir);
      try {
        let items: HistoryEntry[] = [];
        if (activeTabId && api.tabs.getNavHistory) {
          items = await api.tabs.getNavHistory(activeTabId, dir);
        }
        if (items.length === 0) {
          const wsFilter = activeWorkspace?.strictIsolation ? activeWorkspaceId : null;
          items = await api.history.query('', 12, wsFilter);
        }
        setNavHistoryItems(items);
      } catch {
        setNavHistoryItems([]);
      }
    },
    [api, activeTabId, activeWorkspace?.strictIsolation, activeWorkspaceId]
  );

  const startLongPress = (dir: 'back' | 'forward', disabled: boolean) => {
    if (disabled) return;
    clearLongPress();
    longPressTriggeredRef.current = false;
    longPressTimerRef.current = window.setTimeout(() => {
      longPressTimerRef.current = null;
      longPressTriggeredRef.current = true;
      void openNavHistoryMenu(dir);
    }, 450);
  };

  const cycleWorkspaceByWheel = (e: React.WheelEvent<HTMLButtonElement>) => {
    if (workspaces.length < 2) return;
    const now = Date.now();
    if (now - lastWheelWorkspaceSwitchRef.current < 180) return;
    lastWheelWorkspaceSwitchRef.current = now;
    const idx = workspaces.findIndex((w) => w.id === activeWorkspaceId);
    if (idx === -1) return;
    const delta = e.deltaY > 0 ? 1 : -1;
    const next = workspaces[(idx + delta + workspaces.length) % workspaces.length];
    if (next && next.id !== activeWorkspaceId) {
      void api.workspaces.switch(next.id);
    }
  };

  const renderedHorizontalItems = useMemo(() => {
    const seenGroups = new Set<string>();
    const nodes: React.ReactNode[] = [];
    const ungroupedSet = new Set(ungroupedDomains);

    let i = 0;
    while (i < unpinnedTabs.length) {
      const tab = unpinnedTabs[i];
      if (!tab) break;
      if (tab.groupId && groupMap.has(tab.groupId)) {
        const grp = groupMap.get(tab.groupId)!;
        const hex = getGroupColorHex(grp.color);
        if (!seenGroups.has(grp.id)) {
          seenGroups.add(grp.id);
          const count = unpinnedTabs.filter((x) => x.groupId === grp.id).length;
          nodes.push(
            <button
              key={`grp-${grp.id}`}
              type="button"
              onClick={() => api.groups.update(grp.id, { collapsed: !grp.collapsed })}
              onContextMenu={(e) => {
                e.preventDefault();
                e.stopPropagation();
                setTabContextMenu(null);
                setGroupContextMenu({ group: grp, x: e.clientX, y: e.clientY });
              }}
              className="app-no-drag flex items-center gap-1 h-[calc(var(--aether-tab-h,34px)-8px)] px-2 rounded-lg text-[11px] font-semibold shrink-0 shadow-sm transition-[opacity,transform] hover:opacity-90 active:scale-[0.97]"
              style={{ backgroundColor: hex, color: getContrastTextColor(hex) }}
              title={`${grp.name} (${count})`}
            >
              {grp.collapsed ? (
                <ChevronRight className="w-3 h-3" />
              ) : (
                <ChevronDown className="w-3 h-3" />
              )}
              <span className="max-w-[84px] truncate">{grp.name}</span>
              {grp.collapsed && (
                <span className="px-1 rounded bg-black/15 text-[10px] tabular-nums">{count}</span>
              )}
            </button>
          );
        }
        if (!grp.collapsed) {
          nodes.push(
            <TabItem
              key={tab.id}
              tab={tab}
              isActive={tab.id === activeTabId}
              isSelected={selectedSet.has(tab.id)}
              tabIndex={tab.id === activeTabId ? 0 : -1}
              isInSplit={
                splitView.enabled &&
                (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
              }
              variant="horizontal"
              capsule
              reducedMotion={ecoReducedMotion}
              groupColorHex={hex}
              workspaceColorHex={workspaceColorHex}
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
                tab.isPinned,
                'horizontal',
                visibleUnpinnedIds
              )}
              dropIndicator={null}
              onHoverStart={handleHoverStart}
              onHoverEnd={handleHoverEnd}
            />
          );
        }
        i++;
        continue;
      }

      const islandKey = getTabIslandKey(tab, settings.autoTabIslands, ungroupedSet);
      if (islandKey) {
        let j = i + 1;
        while (j < unpinnedTabs.length) {
          const next = unpinnedTabs[j];
          if (!next) break;
          if (next.groupId && groupMap.has(next.groupId)) break;
          const nextKey = getTabIslandKey(next, settings.autoTabIslands, ungroupedSet);
          if (nextKey !== islandKey) break;
          j++;
        }

        if (j - i >= 2) {
          const islandTabs = unpinnedTabs.slice(i, j);
          const islandId = `island-${islandKey}-${i}`;
          const colorHex = getIslandColor(islandKey);
          const hasActive = islandTabs.some((x) => x.id === activeTabId);
          const isCollapsed = Boolean(collapsedIslands[islandKey]) && !hasActive;
          const shortLabel = islandKey.split('.')[0] || islandKey;

          nodes.push(
            <div
              key={islandId}
              className="relative flex items-center gap-0.5 px-1 py-0.5 rounded-xl shrink-0 border"
              style={{
                backgroundColor: `${colorHex}12`,
                borderColor: `${colorHex}2e`,
              }}
            >
              <div
                className="app-no-drag flex items-center gap-0.5 h-[calc(var(--aether-tab-h,34px)-8px)] pl-1.5 pr-1 rounded-lg text-[10.5px] font-semibold shrink-0 border bg-chrome-surface text-chrome shadow-sm"
                style={{ borderColor: `${colorHex}66` }}
              >
                <button
                  type="button"
                  title={`${isCollapsed ? t('islands.expand') : t('islands.collapse')}: ${islandKey} (${islandTabs.length})`}
                  onClick={() => toggleIslandCollapsed(islandKey)}
                  className="flex items-center gap-1 hover:text-accent"
                >
                  <span
                    aria-hidden="true"
                    className="w-2 h-2 rounded-full shrink-0"
                    style={{ backgroundColor: colorHex }}
                  />
                  {isCollapsed ? (
                    <ChevronRight className="w-2.5 h-2.5 text-chrome-muted" />
                  ) : (
                    <ChevronDown className="w-2.5 h-2.5 text-chrome-muted" />
                  )}
                  <span className="max-w-[58px] truncate capitalize">{shortLabel}</span>
                  <span className="text-chrome-muted tabular-nums">{islandTabs.length}</span>
                </button>
                <button
                  type="button"
                  aria-label={t('islands.ungroup')}
                  title={t('islands.ungroup')}
                  onClick={(e) => {
                    e.stopPropagation();
                    ungroupIslandDomain(islandKey);
                  }}
                  className="p-0.5 rounded text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
                >
                  <X className="w-2.5 h-2.5" />
                </button>
              </div>
              {!isCollapsed &&
                islandTabs.map((it) => (
                  <TabItem
                    key={it.id}
                    tab={it}
                    isActive={it.id === activeTabId}
                    isSelected={selectedSet.has(it.id)}
                    tabIndex={it.id === activeTabId ? 0 : -1}
                    isInSplit={
                      splitView.enabled &&
                      (splitView.leftTabId === it.id || splitView.rightTabId === it.id)
                    }
                    variant="horizontal"
                    capsule
                    reducedMotion={ecoReducedMotion}
                    islandColorHex={colorHex}
                    workspaceColorHex={workspaceColorHex}
                    onActivate={handleActivate}
                    onMultiSelect={handleMultiSelect}
                    onClose={handleClose}
                    onToggleMute={handleToggleMute}
                    onContextMenu={handleContextMenu}
                    onPointerDownTab={handleTabPointerDown}
                    isDragging={dragState?.tabId === it.id}
                    isDetaching={dragState?.tabId === it.id && dragState.isDetaching}
                    dragStyle={getTabDragTransformStyle(
                      dragState,
                      it.id,
                      it.isPinned,
                      'horizontal',
                      visibleUnpinnedIds
                    )}
                    dropIndicator={null}
                    onHoverStart={handleHoverStart}
                    onHoverEnd={handleHoverEnd}
                  />
                ))}
            </div>
          );
          i = j;
          continue;
        }
      }

      nodes.push(
        <TabItem
          key={tab.id}
          tab={tab}
          isActive={tab.id === activeTabId}
          isSelected={selectedSet.has(tab.id)}
          tabIndex={tab.id === activeTabId ? 0 : -1}
          isInSplit={
            splitView.enabled &&
            (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
          }
          variant="horizontal"
          capsule
          reducedMotion={ecoReducedMotion}
          workspaceColorHex={workspaceColorHex}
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
            tab.isPinned,
            'horizontal',
            visibleUnpinnedIds
          )}
          dropIndicator={null}
          onHoverStart={handleHoverStart}
          onHoverEnd={handleHoverEnd}
        />
      );
      i++;
    }
    return nodes;
  }, [
    ecoReducedMotion,
    unpinnedTabs,
    visibleUnpinnedIds,
    groupMap,
    activeTabId,
    selectedSet,
    splitView,
    api,
    settings.autoTabIslands,
    ungroupedDomains,
    collapsedIslands,
    toggleIslandCollapsed,
    ungroupIslandDomain,
    workspaceColorHex,
    handleActivate,
    handleMultiSelect,
    handleClose,
    handleToggleMute,
    handleContextMenu,
    setTabContextMenu,
    dragState,
    handleTabPointerDown,
    handleHoverStart,
    handleHoverEnd,
    t,
  ]);

  const renderedPinnedTabs = useMemo(
    () =>
      pinnedTabs.map((tab) => (
        <TabItem
          key={tab.id}
          tab={tab}
          isActive={tab.id === activeTabId}
          isSelected={selectedSet.has(tab.id)}
          tabIndex={tab.id === activeTabId ? 0 : -1}
          isInSplit={
            splitView.enabled &&
            (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
          }
          variant="horizontal"
          capsule
          reducedMotion={ecoReducedMotion}
          workspaceColorHex={workspaceColorHex}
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
            tab.isPinned,
            'horizontal',
            pinnedIds
          )}
          dropIndicator={null}
          onHoverStart={handleHoverStart}
          onHoverEnd={handleHoverEnd}
        />
      )),
    [
      pinnedTabs,
      pinnedIds,
      activeTabId,
      selectedSet,
      splitView,
      ecoReducedMotion,
      workspaceColorHex,
      handleActivate,
      handleMultiSelect,
      handleClose,
      handleToggleMute,
      handleContextMenu,
      handleTabPointerDown,
      dragState,
      handleHoverStart,
      handleHoverEnd,
    ]
  );

  const handleBarMouseDown = useWindowDragHandle({
    onToggleMaximize: () => api.window.toggleMaximize(),
  });

  const hoveredTab = hoverInfo ? tabs.find((tab) => tab.id === hoverInfo.tabId) ?? null : null;
  const moreToolsLabel = t('toolbar.moreTools');
  const { tunnelStatus } = useTunnel();
  const isDarkTheme = resolveThemePolarity(settings.theme) === 'dark';

  return (
    <header
      onMouseDown={handleBarMouseDown}
      className={`aether-island-bar relative app-drag flex items-center pl-2 pr-0 select-none shrink-0 gap-1.5 overflow-hidden ${
        ecoReducedMotion ? 'bg-chrome-bg' : 'aether-glass border-b border-chrome'
      } ${settings.compactMode ? 'h-[44px]' : 'h-[50px]'}`}
    >
      {/* Navigation Ghost Cluster + Glass Drawer Toggle + Compact Workspace Orb */}
      <div className="app-no-drag flex items-center gap-0.5 shrink-0">
        <NavButton
          buttonRef={backBtnRef}
          label={t('toolbar.back')}
          disabled={!activeTab?.canGoBack}
          onPointerDown={(e) => {
            if (e.button === 0) startLongPress('back', !activeTab?.canGoBack);
          }}
          onPointerUp={clearLongPress}
          onPointerLeave={clearLongPress}
          onPointerCancel={clearLongPress}
          onContextMenu={(e) => {
            if (!activeTab?.canGoBack) return;
            e.preventDefault();
            void openNavHistoryMenu('back');
          }}
          onClick={() => {
            if (longPressTriggeredRef.current) {
              longPressTriggeredRef.current = false;
              return;
            }
            if (activeTabId) void api.tabs.goBack(activeTabId);
          }}
        >
          <ArrowLeft className="w-4 h-4" />
        </NavButton>
        <NavButton
          buttonRef={forwardBtnRef}
          label={t('toolbar.forward')}
          disabled={!activeTab?.canGoForward}
          onPointerDown={(e) => {
            if (e.button === 0) startLongPress('forward', !activeTab?.canGoForward);
          }}
          onPointerUp={clearLongPress}
          onPointerLeave={clearLongPress}
          onPointerCancel={clearLongPress}
          onContextMenu={(e) => {
            if (!activeTab?.canGoForward) return;
            e.preventDefault();
            void openNavHistoryMenu('forward');
          }}
          onClick={() => {
            if (longPressTriggeredRef.current) {
              longPressTriggeredRef.current = false;
              return;
            }
            if (activeTabId) void api.tabs.goForward(activeTabId);
          }}
        >
          <ArrowRight className="w-4 h-4" />
        </NavButton>
        <NavButton
          label={activeTab?.isLoading ? t('toolbar.stop') : t('toolbar.reload')}
          onClick={(e) => {
            if (!activeTabId) return;
            if (activeTab?.isLoading) api.tabs.stop(activeTabId);
            else api.tabs.reload(activeTabId, e.shiftKey || e.ctrlKey || e.metaKey);
          }}
          onMouseDown={(e) => {
            if (e.button === 1) e.preventDefault();
          }}
          onAuxClick={(e) => {
            if (e.button === 1 && activeTabId) {
              e.preventDefault();
              void api.tabs.duplicate(activeTabId);
            }
          }}
        >
          {activeTab?.isLoading ? (
            <X className="w-4 h-4" />
          ) : (
            <RotateCw className="w-3.5 h-3.5" />
          )}
        </NavButton>
      </div>

      <button
        type="button"
        aria-label={t('controlCenter.glassDrawer')}
        aria-expanded={Boolean(glassDrawerOpen)}
        title={t('controlCenter.glassDrawer')}
        onClick={() => setGlassDrawerOpen?.(!glassDrawerOpen)}
        className={`app-no-drag relative z-10 hidden min-[760px]:inline-flex items-center gap-1.5 h-8 px-2.5 rounded-xl border text-[11.5px] font-semibold shrink-0 transition-[background-color,border-color,color,transform] active:scale-[0.97] ${
          glassDrawerOpen
            ? 'bg-accent-soft border-accent text-accent surface-specular'
            : 'bg-chrome-surface/80 border-chrome text-chrome-secondary hover:text-chrome hover:border-chrome-strong hover:bg-chrome-elevated'
        }`}
      >
        <Layers className="w-3.5 h-3.5 shrink-0" />
        <span className="hidden lg:inline">{t('controlCenter.glassDrawer')}</span>
      </button>

      {/* Workspace Orb Pill (scroll wheel cycles workspaces!) */}
      <button
        type="button"
        aria-label={t('workspace.title')}
        aria-expanded={activePopover === 'workspace'}
        title={`${getLocalizedWorkspaceName(activeWorkspace, t)} · ${t('workspace.title')}`}
        onWheel={cycleWorkspaceByWheel}
        onClick={() =>
          setActivePopover(activePopover === 'workspace' ? 'none' : 'workspace')
        }
        className={`app-no-drag relative z-10 flex items-center gap-1.5 h-8 px-2.5 rounded-xl border text-[12px] font-semibold shrink-0 transition-[background-color,border-color,color,transform] active:scale-[0.97] ${
          activePopover === 'workspace'
            ? 'bg-accent-soft border-accent text-accent surface-specular'
            : 'bg-chrome-surface/80 border-chrome text-chrome hover:bg-chrome-elevated hover:border-chrome-strong'
        }`}
      >
        <span
          className="w-2 h-2 rounded-full shrink-0"
          style={{ backgroundColor: workspaceColorHex }}
        />
        <span className="text-chrome-secondary">
          {renderWorkspaceIcon(activeWorkspace?.icon ?? 'globe')}
        </span>
        <span className="hidden 2xl:inline max-w-[84px] truncate">
          {getLocalizedWorkspaceName(activeWorkspace, t)}
        </span>
        <ChevronDown className="w-3 h-3 text-chrome-muted" />
      </button>

      {activeWorkspace?.isPrivate && (
        <span className="app-no-drag hidden sm:inline-flex items-center gap-1 h-5 px-2 rounded-full bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)] border border-violet-500/40 text-[10px] font-semibold shrink-0">
          <Shield className="w-3 h-3" />
          {t('tabs.privateBadge')}
        </span>
      )}

      {/* Morphing Smart Address Capsule */}
      <div className="flex-1 min-w-[96px] sm:min-w-[150px] max-w-[340px] lg:max-w-[440px]">
        <Omnibox compactIsland />
      </div>

      {/* Floating Capsule Tab Strip */}
      <div className="relative z-10 flex items-center flex-1 min-w-[100px] h-full gap-1">
        {scrollState.canLeft && (
          <button
            type="button"
            aria-label={t('tabs.scrollLeft')}
            title={t('tabs.scrollLeft')}
            onClick={() =>
              tabStripRef.current?.scrollBy({
                left: -220,
                behavior: ecoReducedMotion ? 'auto' : 'smooth',
              })
            }
            className="app-no-drag btn-ghost w-6 h-7 shrink-0"
          >
            <ChevronLeft className="w-3.5 h-3.5" />
          </button>
        )}
        <div
          ref={tabStripRef}
          role="tablist"
          onKeyDown={(e) => {
            if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight' && e.key !== 'Home' && e.key !== 'End') {
              return;
            }
            const strip = tabStripRef.current;
            if (!strip) return;
            const tabsEls = Array.from(strip.querySelectorAll<HTMLElement>('[role="tab"]'));
            if (tabsEls.length === 0) return;
            const current = (e.target as HTMLElement | null)?.closest<HTMLElement>('[role="tab"]');
            const idx = current ? tabsEls.indexOf(current) : -1;
            if (idx === -1) return;
            e.preventDefault();
            let nextIdx = idx;
            if (e.key === 'ArrowRight') nextIdx = (idx + 1) % tabsEls.length;
            else if (e.key === 'ArrowLeft') nextIdx = (idx - 1 + tabsEls.length) % tabsEls.length;
            else if (e.key === 'Home') nextIdx = 0;
            else if (e.key === 'End') nextIdx = tabsEls.length - 1;
            tabsEls[nextIdx]?.focus();
          }}
          onWheel={(e) => {
            const el = tabStripRef.current;
            if (!el || el.scrollWidth <= el.clientWidth) return;
            if (Math.abs(e.deltaY) > 0) {
              e.preventDefault();
              el.scrollLeft += e.deltaY;
            }
          }}
          onAuxClick={async (e) => {
            if (e.button !== 1) return;
            const target = e.target as HTMLElement | null;
            if (target?.closest('[role="tab"], button')) return;
            e.preventDefault();
            await api.tabs.create({ activate: true });
            focusOmnibox();
          }}
          className={`relative flex items-center gap-1 min-w-0 flex-1 h-full overflow-x-auto no-scrollbar px-1 rounded-lg transition-colors ${
            externalDropPreview.active ? 'ring-2 ring-inset ring-accent bg-accent-soft/50' : ''
          }`}
        >
          {externalDropPreview.active && (
            <div
              aria-hidden="true"
              className="pointer-events-none absolute top-1.5 bottom-1.5 w-0.5 bg-accent rounded-full shadow-[0_0_8px_var(--aether-accent)] z-40"
              style={{
                left: `calc(${Math.max(0.02, Math.min(0.98, externalDropPreview.ratio ?? 0.5)) * 100}%)`,
              }}
            />
          )}

          {renderedPinnedTabs}

          {pinnedTabs.length > 0 && unpinnedTabs.length > 0 && (
            <div className="w-px h-4 bg-[var(--aether-border-strong)] mx-0.5 shrink-0" />
          )}

          {renderedHorizontalItems}

          {settings.autoTabIslands && ungroupedDomains.length > 0 && (
            <button
              type="button"
              aria-label={t('islands.regroupAll')}
              title={t('islands.regroupAll')}
              onClick={regroupAllIslands}
              className="app-no-drag btn-ghost h-7 px-1.5 text-[10px] gap-1 shrink-0"
            >
              <Layers className="w-3 h-3 text-accent" />
            </button>
          )}

          <button
            type="button"
            aria-label={t('tabs.newTab')}
            title={`${t('tabs.newTab')} (Ctrl+T)`}
            onClick={async () => {
              await api.tabs.create({ activate: true });
              focusOmnibox();
            }}
            className="app-no-drag sticky right-0 z-20 btn-ghost w-7 h-7 ml-0.5 bg-chrome-bg/95 text-chrome-secondary hover:text-chrome shrink-0"
          >
            <Plus className="w-4 h-4" />
          </button>
        </div>
        {scrollState.canRight && (
          <button
            type="button"
            aria-label={t('tabs.scrollRight')}
            title={t('tabs.scrollRight')}
            onClick={() =>
              tabStripRef.current?.scrollBy({
                left: 220,
                behavior: ecoReducedMotion ? 'auto' : 'smooth',
              })
            }
            className="app-no-drag btn-ghost w-6 h-7 shrink-0"
          >
            <ChevronRight className="w-3.5 h-3.5" />
          </button>
        )}
        <div className="min-w-[16px] h-full shrink-0" />
      </div>

      {/* Decluttered Right Utility Cluster */}
      <div className="app-no-drag relative z-10 flex items-center gap-1 shrink-0">
        <FocusTimerPill />
        {mediaTabCount > 0 && (
          <span className="hidden min-[760px]:inline-flex items-center">
            <button
              type="button"
              aria-label={t('media.title')}
              title={t('media.title')}
              onClick={() =>
                setActivePopover(activePopover === 'media' ? 'none' : 'media')
              }
              className={`btn-ghost relative w-8 h-8 shrink-0 ${
                activePopover === 'media'
                  ? 'bg-accent-soft text-accent'
                  : 'text-[var(--aether-success-fg)]'
              }`}
            >
              <Headphones className="w-4 h-4" />
              <span className="absolute -top-0.5 -right-0.5 min-w-[14px] h-[14px] px-0.5 rounded-full bg-[var(--aether-success-fg)] text-[9px] font-bold text-[var(--aether-bg)] flex items-center justify-center tabular-nums">
                {mediaTabCount}
              </span>
            </button>
          </span>
        )}
        <span
          className={
            tunnelStatus.mode !== 'off'
              ? 'hidden min-[760px]:inline-flex items-center'
              : 'hidden min-[1080px]:inline-flex items-center'
          }
        >
          <TunnelStatusButton compactLabelBreakpoint="2xl" />
        </span>
        <span className="hidden min-[1080px]:inline-flex items-center">
          <EcoStatusButton />
        </span>
        <DownloadsBadgeButton className="hidden min-[1080px]:inline-flex" />

        <span className="hidden min-[1080px]:inline-flex items-center gap-0.5">
          <NavButton
            label={splitView.enabled ? t('split.exit') : t('toolbar.splitView')}
            active={splitView.enabled}
            onClick={() => {
              if (splitView.enabled) void api.splitView.disable();
              else void api.splitView.enable();
            }}
          >
            <Columns2 className="w-4 h-4" />
          </NavButton>
          <NavButton
            label={t('toolbar.sidebar')}
            active={sidebarPanel !== 'none'}
            onClick={() => setSidebarPanel(sidebarPanel !== 'none' ? 'none' : 'ai')}
          >
            <Sparkles className="w-4 h-4" />
          </NavButton>
        </span>

        <span className="inline-flex min-[1080px]:hidden items-center">
          <button
            ref={overflowBtnRef}
            type="button"
            aria-label={moreToolsLabel}
            aria-expanded={overflowMenuOpen}
            title={moreToolsLabel}
            onClick={() => setOverflowMenuOpen((o) => !o)}
            className={`btn-ghost w-8 h-8 shrink-0 ${
              overflowMenuOpen ? 'bg-accent-soft text-accent' : ''
            }`}
          >
            <ChevronsRight className="w-4 h-4" />
          </button>
        </span>

        <button
          type="button"
          data-control-center-anchor="island"
          aria-label={t('controlCenter.title')}
          aria-expanded={activePopover === 'control-center'}
          title={t('controlCenter.title')}
          onClick={() => {
            if (activePopover !== 'control-center') setControlCenterAnchorSource('island');
            setActivePopover(activePopover === 'control-center' ? 'none' : 'control-center');
          }}
          className={`inline-flex items-center gap-1.5 h-7 px-2.5 rounded-full border text-[11px] font-semibold shrink-0 transition-[background-color,border-color,color,transform] active:scale-[0.97] ${
            activePopover === 'control-center'
              ? 'bg-accent-soft border-accent text-accent surface-specular'
              : 'bg-chrome-surface/85 border-chrome text-chrome-secondary hover:text-chrome hover:border-chrome-strong hover:bg-chrome-elevated'
          }`}
        >
          <span
            aria-hidden="true"
            className={`w-1.5 h-1.5 rounded-full ${
              settings.shield.enabled ? 'bg-[var(--aether-success-fg)]' : 'bg-[var(--aether-warning-fg)]'
            }`}
          />
          <SlidersHorizontal className="w-3.5 h-3.5" />
          <span className="hidden xl:inline">{t('controlCenter.title')}</span>
        </button>

        <NavButton
          label={t('controlCenter.switchToVertical')}
          className="hidden min-[1080px]:inline-flex"
          onClick={() =>
            void api.settings.update({
              tabLayout: 'vertical',
              chromeStyle: 'spatial',
            })
          }
        >
          <PanelLeft className="w-4 h-4" />
        </NavButton>

        <NavButton
          label={t('controlCenter.toggleTheme')}
          className="hidden min-[1080px]:inline-flex"
          onClick={() =>
            void api.settings.update({
              theme: isDarkTheme ? 'light' : 'dark',
            })
          }
        >
          {isDarkTheme ? <Sun className="w-4 h-4" /> : <Moon className="w-4 h-4" />}
        </NavButton>

        <NavButton
          label={t('toolbar.menu')}
          active={activePopover === 'menu'}
          onClick={() =>
            setActivePopover(activePopover === 'menu' ? 'none' : 'menu')
          }
        >
          <MoreHorizontal className="w-4 h-4" />
        </NavButton>
      </div>

      {/* Native Windows Window Controls */}
      <div className="app-no-drag relative z-10 flex items-center h-full shrink-0 ml-0.5">
        <button
          type="button"
          aria-label={t('titlebar.minimize')}
          title={t('titlebar.minimize')}
          onClick={() => api.window.minimize()}
          className="flex items-center justify-center w-10 h-full text-chrome-secondary hover:text-chrome hover:bg-chrome-hover active:bg-chrome-elevated transition-colors"
        >
          <Minus className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          data-aether-max-button="true"
          aria-label={windowState.isMaximized ? t('titlebar.restore') : t('titlebar.maximize')}
          title={windowState.isMaximized ? t('titlebar.restore') : t('titlebar.maximize')}
          onClick={() => api.window.toggleMaximize()}
          className="flex items-center justify-center w-10 h-full text-chrome-secondary hover:text-chrome hover:bg-chrome-hover active:bg-chrome-elevated transition-colors"
        >
          {windowState.isMaximized ? (
            <Copy className="w-3 h-3" />
          ) : (
            <Square className="w-3 h-3" />
          )}
        </button>
        <button
          type="button"
          aria-label={t('common.close')}
          title={t('common.close')}
          onClick={() => api.window.close()}
          className="flex items-center justify-center w-10 h-full text-chrome-secondary hover:text-white hover:bg-rose-600 active:bg-rose-700 transition-colors"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>

      {/* Back / Forward Long-Press & Right-Click History Dropdown */}
      <AnchoredPopover
        isOpen={navHistoryMenu !== null}
        onClose={() => setNavHistoryMenu(null)}
        anchorRef={navHistoryMenu === 'forward' ? forwardBtnRef : backBtnRef}
        align="start"
        widthClassName="w-72 max-w-[calc(100vw-16px)]"
        ariaLabel={t('history.title')}
        title={t('history.title')}
        icon={<Clock className="w-3.5 h-3.5 text-accent" />}
      >
        <div className="py-1.5 text-[12px] text-chrome">
          {navHistoryItems.length === 0 ? (
            <div className="px-3 py-3 text-chrome-muted text-[11px]">{t('history.empty')}</div>
          ) : (
            navHistoryItems.map((entry) => (
              <button
                key={entry.id}
                type="button"
                onClick={(e) => {
                  setNavHistoryMenu(null);
                  if (e.ctrlKey || e.metaKey) {
                    void api.tabs.create({ url: entry.url, activate: false });
                  } else if (activeTabId) {
                    void api.tabs.navigate(activeTabId, entry.url);
                  } else {
                    void api.tabs.create({ url: entry.url, activate: true });
                  }
                }}
                onMouseDown={(e) => {
                  if (e.button === 1) e.preventDefault();
                }}
                onAuxClick={(e) => {
                  if (e.button === 1) {
                    e.preventDefault();
                    setNavHistoryMenu(null);
                    void api.tabs.create({ url: entry.url, activate: false });
                  }
                }}
                className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-chrome-hover text-left"
              >
                {isSafeChromeImageSrc(entry.favicon) ? (
                  <img
                    src={entry.favicon}
                    alt=""
                    className="w-3.5 h-3.5 rounded-sm shrink-0 object-contain"
                    onError={(e) => {
                      e.currentTarget.style.display = 'none';
                    }}
                  />
                ) : (
                  <Globe className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
                )}
                <div className="min-w-0 flex-1">
                  <div className="truncate font-medium">{entry.title || entry.url}</div>
                  <div className="truncate text-[10px] text-chrome-muted">{entry.url}</div>
                </div>
              </button>
            ))
          )}
        </div>
      </AnchoredPopover>

      {/* Responsive Overflow Popover below 1080px */}
      <AnchoredPopover
        isOpen={overflowMenuOpen}
        onClose={() => setOverflowMenuOpen(false)}
        anchorRef={overflowBtnRef}
        align="end"
        widthClassName="w-64 max-w-[calc(100vw-16px)]"
        ariaLabel={moreToolsLabel}
      >
        <div className="py-1.5 text-[12px] text-chrome">
          <OverflowItem
            icon={<Search className="w-4 h-4 text-accent" />}
            label={t('tabs.searchTabs')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('tab-search');
            }}
          />
          <OverflowItem
            className="min-[760px]:hidden"
            icon={<Layers className="w-4 h-4 text-accent" />}
            label={t('controlCenter.glassDrawer')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setGlassDrawerOpen?.(!glassDrawerOpen);
            }}
          />
          {mediaTabCount > 0 && (
            <OverflowItem
              className="min-[760px]:hidden"
              icon={<Headphones className="w-4 h-4 text-[var(--aether-success-fg)]" />}
              label={`${t('media.title')} (${mediaTabCount})`}
              onClick={() => {
                setOverflowMenuOpen(false);
                setActivePopover('media');
              }}
            />
          )}
          <OverflowItem
            className={tunnelStatus.mode === 'off' ? '' : 'min-[760px]:hidden'}
            icon={<GlobeLock className="w-4 h-4 text-accent" />}
            label={t('tunnel.title')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('tunnel');
            }}
          />
          <OverflowItem
            icon={<Leaf className="w-4 h-4 text-[var(--aether-success-fg)]" />}
            label={t('eco.title')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('eco');
            }}
          />
          <OverflowItem
            icon={<Download className="w-4 h-4" />}
            label={t('toolbar.downloads')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('downloads');
            }}
          />
          <div className="my-1 border-t border-chrome" />
          <OverflowItem
            icon={<Sparkles className="w-4 h-4 text-accent" />}
            label={t('ai.title')}
            onClick={() => {
              setOverflowMenuOpen(false);
              toggleSidebarPanel('ai');
            }}
          />
          <OverflowItem
            icon={<Columns2 className="w-4 h-4" />}
            label={splitView.enabled ? t('split.exit') : t('toolbar.splitView')}
            onClick={() => {
              setOverflowMenuOpen(false);
              if (splitView.enabled) void api.splitView.disable();
              else void api.splitView.enable();
            }}
          />
          <OverflowItem
            icon={<Camera className="w-4 h-4" />}
            label={t('screenshot.title')}
            onClick={() => {
              setOverflowMenuOpen(false);
              setActivePopover('screenshot');
            }}
          />
          <OverflowItem
            icon={<PanelLeft className="w-4 h-4" />}
            label={t('controlCenter.switchToVertical')}
            onClick={() => {
              setOverflowMenuOpen(false);
              void api.settings.update({
                tabLayout: 'vertical',
                chromeStyle: 'spatial',
              });
            }}
          />
          <OverflowItem
            icon={isDarkTheme ? <Sun className="w-4 h-4" /> : <Moon className="w-4 h-4" />}
            label={t('controlCenter.toggleTheme')}
            onClick={() => {
              setOverflowMenuOpen(false);
              void api.settings.update({
                theme: isDarkTheme ? 'light' : 'dark',
              });
            }}
          />
        </div>
      </AnchoredPopover>

      {hoveredTab && hoverInfo && !dragState && (
        <TabHoverCard
          tab={hoveredTab}
          anchorRect={hoverInfo.rect}
          orientation="horizontal"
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

      {activeTab?.isLoading && (
        <div className="pointer-events-none absolute bottom-0 left-0 right-0 h-[2px] bg-transparent overflow-hidden z-20">
          <div className="h-full bg-accent rounded-full aether-loading-bar" />
        </div>
      )}
    </header>
  );
});

UnifiedIslandBar.displayName = 'UnifiedIslandBar';
