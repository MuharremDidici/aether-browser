import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { Tab, TabGroup } from '@shared/types';
import {
  useActiveTab,
  useApi,
  useModalOverlayState,
  useOmniboxOverlay,
  useOverlayActions,
  usePopoverState,
  useSettingsCore,
  useTabsList,
} from '../../../store/useBrowserStore';
import {
  getTabIslandKey,
  getVisibleTabStripTabs,
  useTabIslands,
} from '../../../store/tabIslands';
import { startWindowDrag } from '../../../services/aetherClient';
import { useLatestRef } from '../../../hooks/useLatestRef';
import { useTabDrag } from '../../../hooks/useTabDrag';
import { fireAndForgetIpc } from '../../../utils/ipcHelpers';
import {
  SHARED_DIAL_COLORS,
  getGroupColorVar,
  normalizeHexColor,
  shouldReduceMotionForEco,
} from '../../../utils/theme';
import {
  clearTabSelection,
  pruneTabSelection,
  selectTabRange,
  toggleTabSelection,
  useSelectedTabIds,
} from '../../TabItem';
import type { GroupContextMenuState } from '../../TabGroupContextMenu';
import type { IslandContextMenuState } from '../TabIslandContextMenu';

export function useHorizontalTabStrip() {
  const api = useApi();
  const { settings } = useSettingsCore();
  const {
    tabs,
    workspaceTabs,
    tabStripScope,
    lockedWorkspaceIds,
    tabGroups,
    workspaces,
    activeWorkspace,
    activeWorkspaceId,
    splitView,
  } = useTabsList();
  const { activeTabId } = useActiveTab();
  const { activePopover, setActivePopover } = usePopoverState();
  const { tabContextMenu } = useModalOverlayState();
  const { setTabContextMenu, focusOmnibox, closeAllOverlays } = useOverlayActions();
  const { omniboxDropdownOpen } = useOmniboxOverlay();
  const selectedTabIds = useSelectedTabIds();

  const tabStripRef = useRef<HTMLDivElement>(null);
  const activeTabIdRef = useLatestRef(activeTabId);
  const ecoReducedMotion = shouldReduceMotionForEco(settings.eco?.mode);

  const [scrollState, setScrollState] = useState({ canLeft: false, canRight: false });
  const [hoverInfo, setHoverInfo] = useState<{ tabId: string; rect: DOMRect } | null>(null);
  const [groupContextMenu, setGroupContextMenu] = useState<GroupContextMenuState | null>(null);
  const [islandContextMenu, setIslandContextMenu] = useState<IslandContextMenuState | null>(null);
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

  useEffect(() => clearHoverTimer, [clearHoverTimer]);

  const effectiveScope =
    settings.tabStripScope === 'unified' || tabStripScope === 'unified'
      ? 'unified'
      : 'workspace';
  const lockedIdSet = useMemo(() => new Set(lockedWorkspaceIds ?? []), [lockedWorkspaceIds]);
  const isUnifiedStrip = Boolean(
    effectiveScope === 'unified' &&
      activeWorkspace &&
      !activeWorkspace.isPrivate &&
      !activeWorkspace.strictIsolation &&
      !activeWorkspace.lockedByBiometric &&
      !lockedIdSet.has(activeWorkspace.id)
  );
  const stripTabs = useMemo(
    () =>
      isUnifiedStrip
        ? getVisibleTabStripTabs(tabs, workspaces, activeWorkspaceId, 'unified', lockedIdSet)
        : workspaceTabs,
    [isUnifiedStrip, tabs, workspaces, activeWorkspaceId, lockedIdSet, workspaceTabs]
  );

  useEffect(() => {
    const validIds = new Set(stripTabs.map((tab) => tab.id));
    pruneTabSelection(validIds);
  }, [stripTabs]);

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
    ? normalizeHexColor(activeWorkspace.accentOverride) ?? getGroupColorVar(activeWorkspace.color)
    : SHARED_DIAL_COLORS[0];
  const workspaceColorById = useMemo(() => {
    const map = new Map<string, string>();
    for (const ws of workspaces) {
      map.set(ws.id, normalizeHexColor(ws.accentOverride) ?? getGroupColorVar(ws.color));
    }
    return map;
  }, [workspaces]);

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
      fireAndForgetIpc(api.tabs.dragHover(active), { label: 'useHorizontalTabStrip.dragHover' });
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

  const dragStateRef = useLatestRef(dragState);
  const hoverSuppressedRef = useLatestRef(
    Boolean(
      dragState ||
        activePopover !== 'none' ||
        tabContextMenu !== null ||
        groupContextMenu !== null ||
        islandContextMenu !== null ||
        omniboxDropdownOpen
    )
  );

  useEffect(() => {
    if (
      dragState ||
      activePopover !== 'none' ||
      tabContextMenu !== null ||
      groupContextMenu !== null ||
      islandContextMenu !== null ||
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
    islandContextMenu,
    omniboxDropdownOpen,
    clearHoverTimer,
  ]);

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
    [clearHoverTimer, lastDragEndedAtRef]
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
    const maxScroll = Math.max(0, el.scrollWidth - el.clientWidth);
    if (maxScroll <= 0) {
      setScrollState((prev) =>
        prev.canLeft || prev.canRight ? { canLeft: false, canRight: false } : prev
      );
      return;
    }
    const isRtl =
      typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
    const absLeft = Math.abs(el.scrollLeft);
    // DES-03/UX-02: Normalize signed Chromium/WebView2 RTL scrollLeft (0 at start/right, -maxScroll at end/left)
    const canLeft = isRtl ? el.scrollWidth - el.clientWidth - absLeft > 4 : el.scrollLeft > 4;
    const canRight = isRtl ? absLeft > 4 : el.scrollWidth - el.clientWidth - el.scrollLeft > 4;
    setScrollState((prev) =>
      prev.canLeft === canLeft && prev.canRight === canRight ? prev : { canLeft, canRight }
    );
  }, []);

  const groupMap = useMemo(() => {
    const visibleWorkspaceIds = new Set<string>([activeWorkspaceId]);
    if (isUnifiedStrip) {
      for (const tab of stripTabs) {
        if (tab.workspaceId) visibleWorkspaceIds.add(tab.workspaceId);
      }
    }
    const map = new Map<string, TabGroup>();
    for (const g of tabGroups) {
      if (visibleWorkspaceIds.has(g.workspaceId)) map.set(g.id, g);
    }
    return map;
  }, [tabGroups, activeWorkspaceId, isUnifiedStrip, stripTabs]);

  const pinnedTabs = useMemo(() => stripTabs.filter((tab) => tab.isPinned), [stripTabs]);
  const unpinnedTabs = useMemo(() => stripTabs.filter((tab) => !tab.isPinned), [stripTabs]);
  const pinnedIds = useMemo(() => pinnedTabs.map((tab) => tab.id), [pinnedTabs]);

  const visibleUnpinnedIds = useMemo(() => {
    const ids: string[] = [];
    const ungroupedSet = new Set(ungroupedDomains);
    const groupMembersMap = new Map<string, Tab[]>();
    for (const ut of unpinnedTabs) {
      if (ut.groupId && groupMap.has(ut.groupId)) {
        const members = groupMembersMap.get(ut.groupId);
        if (members) {
          members.push(ut);
        } else {
          groupMembersMap.set(ut.groupId, [ut]);
        }
      }
    }
    const seenGroups = new Set<string>();
    let i = 0;
    while (i < unpinnedTabs.length) {
      const tab = unpinnedTabs[i];
      if (!tab) break;
      if (tab.groupId && groupMap.has(tab.groupId)) {
        const grp = groupMap.get(tab.groupId)!;
        if (!seenGroups.has(grp.id)) {
          seenGroups.add(grp.id);
          if (!grp.collapsed) {
            const members = groupMembersMap.get(grp.id) ?? [tab];
            for (const member of members) ids.push(member.id);
          }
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

  const focusableTabId = useMemo(() => {
    if (activeTabId && allVisibleTabIds.includes(activeTabId)) return activeTabId;
    return allVisibleTabIds[0] ?? null;
  }, [activeTabId, allVisibleTabIds]);

  // Keep scroll chevrons synced whenever strip resizes OR groups/islands expand/collapse
  useEffect(() => {
    syncScrollButtons();
    const raf =
      typeof window !== 'undefined'
        ? window.requestAnimationFrame(() => syncScrollButtons())
        : null;
    const el = tabStripRef.current;
    if (!el) {
      return () => {
        if (raf !== null) window.cancelAnimationFrame(raf);
      };
    }
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(syncScrollButtons) : null;
    ro?.observe(el);
    const onScroll = () => {
      syncScrollButtons();
      clearHoverTimer();
      setHoverInfo(null);
    };
    el.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      if (raf !== null) window.cancelAnimationFrame(raf);
      ro?.disconnect();
      el.removeEventListener('scroll', onScroll);
    };
  }, [
    syncScrollButtons,
    clearHoverTimer,
    stripTabs.length,
    visibleUnpinnedIds.length,
    pinnedIds.length,
    collapsedIslands,
  ]);

  useEffect(() => {
    const strip = tabStripRef.current;
    if (!strip || !activeTabId) return;
    const activeEl = strip.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]');
    activeEl?.scrollIntoView({
      behavior: ecoReducedMotion ? 'auto' : 'smooth',
      inline: 'nearest',
      block: 'nearest',
    });
  }, [activeTabId, stripTabs.length, ecoReducedMotion]);

  const handleActivate = useCallback(
    (id: string) => {
      clearTabSelection();
      closeAllOverlays(activeTabIdRef.current);
      fireAndForgetIpc(api.tabs.activate(id), { label: 'useHorizontalTabStrip.activateTab' });
    },
    [api, closeAllOverlays, activeTabIdRef]
  );

  const handleMultiSelect = useCallback(
    (e: React.PointerEvent<HTMLDivElement>, tab: Tab) => {
      if (e.shiftKey) {
        selectTabRange(allVisibleTabIds, tab.id, activeTabIdRef.current);
      } else if (e.ctrlKey || e.metaKey) {
        toggleTabSelection(tab.id, activeTabIdRef.current);
      }
    },
    [allVisibleTabIds, activeTabIdRef]
  );

  const handleClose = useCallback(
    (id: string) => {
      fireAndForgetIpc(api.tabs.close(id), { label: 'useHorizontalTabStrip.closeTab' });
    },
    [api]
  );
  const handleToggleMute = useCallback(
    (id: string) => {
      fireAndForgetIpc(api.tabs.toggleMute(id), { label: 'useHorizontalTabStrip.toggleMute' });
    },
    [api]
  );
  const handleContextMenu = useCallback(
    (e: React.MouseEvent, tabId: string) => {
      e.preventDefault();
      setGroupContextMenu(null);
      setIslandContextMenu(null);
      setTabContextMenu({ tabId, x: e.clientX, y: e.clientY });
    },
    [setTabContextMenu]
  );

  const selectedSet = useMemo(() => new Set(selectedTabIds), [selectedTabIds]);
  const hoveredTab = hoverInfo ? tabs.find((tab) => tab.id === hoverInfo.tabId) ?? null : null;

  return {
    api,
    settings,
    workspaces,
    activeTabId,
    splitView,
    activePopover,
    setActivePopover,
    setTabContextMenu,
    focusOmnibox,
    tabStripRef,
    ecoReducedMotion,
    scrollState,
    hoverInfo,
    hoveredTab,
    groupContextMenu,
    setGroupContextMenu,
    islandContextMenu,
    setIslandContextMenu,
    externalDropPreview,
    isUnifiedStrip,
    ungroupedDomains,
    collapsedIslands,
    ungroupIslandDomain,
    regroupAllIslands,
    toggleIslandCollapsed,
    workspaceColorHex,
    workspaceColorById,
    dragState,
    handleTabPointerDown,
    handleHoverStart,
    handleHoverEnd,
    groupMap,
    pinnedTabs,
    unpinnedTabs,
    pinnedIds,
    visibleUnpinnedIds,
    stripTabs,
    focusableTabId,
    selectedSet,
    handleActivate,
    handleMultiSelect,
    handleClose,
    handleToggleMute,
    handleContextMenu,
    handleReorder,
  };
}
