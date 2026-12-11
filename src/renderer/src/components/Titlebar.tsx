import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Copy,
  Layers,
  Minus,
  Plus,
  Search,
  Shield,
  Square,
  X,
} from 'lucide-react';
import type { Tab, TabGroup } from '@shared/types';
import {
  useOmniboxOverlay,
  useOverlay,
  useSettings,
  useTabsCore,
  useWindowState,
} from '../store/useBrowserStore';
import {
  getIslandColor,
  getTabIslandKey,
  useTabIslands,
} from '../store/tabIslands';
import { aetherExtras, startWindowDrag } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { getTabDragTransformStyle, useTabDrag } from '../hooks/useTabDrag';
import { getContrastTextColor, getGroupColorHex, normalizeHexColor } from '../utils/theme';
import { renderWorkspaceIcon } from './chrome/ToolbarPrimitives';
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

export const Titlebar: React.FC = React.memo(() => {
  const { api, settings } = useSettings();
  const {
    tabs,
    workspaceTabs,
    activeTabId,
    tabGroups,
    workspaces,
    activeWorkspace,
    activeWorkspaceId,
    splitView,
  } = useTabsCore();
  const { windowState } = useWindowState();
  const {
    activePopover,
    setActivePopover,
    tabContextMenu,
    setTabContextMenu,
    focusOmnibox,
    closeAllOverlays,
  } = useOverlay();
  const { omniboxDropdownOpen } = useOmniboxOverlay();
  const selectedTabIds = useSelectedTabIds();

  const { t } = useI18n();
  const tabStripRef = useRef<HTMLDivElement>(null);
  const activeTabIdRef = useRef(activeTabId);
  activeTabIdRef.current = activeTabId;
  const isHorizontal = settings.tabLayout === 'horizontal';
  const ecoReducedMotion = settings.eco.mode === 'eco' || settings.eco.mode === 'ultra-eco';
  const [scrollState, setScrollState] = useState({ canLeft: false, canRight: false });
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

  useEffect(() => () => clearHoverTimer(), [clearHoverTimer]);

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
      await aetherExtras.reorderTabs(fromId, toId, placeAfter);
    },
    []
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
  }, [dragState, activePopover, tabContextMenu, groupContextMenu, omniboxDropdownOpen, clearHoverTimer]);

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
      setScrollState((prev) => (prev.canLeft || prev.canRight ? { canLeft: false, canRight: false } : prev));
      return;
    }
    const canLeft = el.scrollLeft > 4;
    const canRight = el.scrollLeft + el.clientWidth < el.scrollWidth - 4;
    setScrollState((prev) =>
      prev.canLeft === canLeft && prev.canRight === canRight ? prev : { canLeft, canRight }
    );
  }, []);

  useEffect(() => {
    if (!isHorizontal) return;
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
  }, [isHorizontal, syncScrollButtons, clearHoverTimer, workspaceTabs.length]);

  const groupMap = useMemo(() => {
    const map = new Map<string, TabGroup>();
    for (const g of tabGroups) {
      if (g.workspaceId === activeWorkspaceId) map.set(g.id, g);
    }
    return map;
  }, [tabGroups, activeWorkspaceId]);

  const pinnedTabs = useMemo(() => workspaceTabs.filter((tab) => tab.isPinned), [workspaceTabs]);
  const unpinnedTabs = useMemo(() => workspaceTabs.filter((tab) => !tab.isPinned), [workspaceTabs]);
  const pinnedIds = useMemo(() => pinnedTabs.map((t) => t.id), [pinnedTabs]);

  // Exact DOM-ordered visible unpinned tab IDs (skipping collapsed groups/islands)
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
  }, [unpinnedTabs, groupMap, settings.autoTabIslands, ungroupedDomains, collapsedIslands, activeTabId]);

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

  // Smoothly keep the active tab scrolled into view inside the horizontal strip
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

  // Group unpinned tabs by manual TabGroup OR Auto Tab Island (consecutive same-domain tabs)
  const renderedHorizontalItems = useMemo(() => {
    if (!isHorizontal) return null;
    const seenGroups = new Set<string>();
    const nodes: React.ReactNode[] = [];
    const ungroupedSet = new Set(ungroupedDomains);

    const isPlainUnpinnedAt = (idx: number): boolean => {
      const candidate = unpinnedTabs[idx];
      if (!candidate) return false;
      if (candidate.groupId && groupMap.has(candidate.groupId)) return false;
      const key = getTabIslandKey(candidate, settings.autoTabIslands, ungroupedSet);
      if (key) {
        const prevSame =
          idx > 0 &&
          unpinnedTabs[idx - 1] &&
          !(unpinnedTabs[idx - 1]!.groupId && groupMap.has(unpinnedTabs[idx - 1]!.groupId!)) &&
          getTabIslandKey(unpinnedTabs[idx - 1]!, settings.autoTabIslands, ungroupedSet) === key;
        const nextSame =
          idx + 1 < unpinnedTabs.length &&
          unpinnedTabs[idx + 1] &&
          !(unpinnedTabs[idx + 1]!.groupId && groupMap.has(unpinnedTabs[idx + 1]!.groupId!)) &&
          getTabIslandKey(unpinnedTabs[idx + 1]!, settings.autoTabIslands, ungroupedSet) === key;
        if (prevSame || nextSame) return false;
      }
      return true;
    };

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
              className="app-no-drag flex items-center gap-1 h-[calc(var(--aether-tab-h,34px)-8px)] px-2 mb-[4px] rounded-lg text-[11px] font-semibold shrink-0 shadow-sm transition-opacity hover:opacity-92"
              style={{ backgroundColor: hex, color: getContrastTextColor(hex) }}
              title={`${grp.name} (${count})`}
            >
              {grp.collapsed ? (
                <ChevronRight className="w-3 h-3" />
              ) : (
                <ChevronDown className="w-3 h-3" />
              )}
              <span className="max-w-[96px] truncate">{grp.name}</span>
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

      // Check for Auto Tab Island: 2+ consecutive ungrouped web tabs sharing islandId or hostname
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
              className="relative flex items-end gap-0.5 px-1 pt-0.5 rounded-t-xl shrink-0 border-x border-t border-transparent"
              style={{
                backgroundColor: `${colorHex}12`,
                borderColor: `${colorHex}26`,
              }}
            >
              <span
                aria-hidden="true"
                className="pointer-events-none absolute top-0 left-2.5 right-2.5 h-[2px] rounded-full opacity-90"
                style={{ backgroundColor: colorHex }}
              />
              <div
                className="app-no-drag flex items-center gap-0.5 h-[calc(var(--aether-tab-h,34px)-8px)] pl-1.5 pr-1 mb-[4px] rounded-lg text-[10.5px] font-semibold shrink-0 border bg-chrome-surface text-chrome shadow-sm"
                style={{
                  borderColor: `${colorHex}66`,
                }}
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
                  <span className="max-w-[64px] truncate capitalize">{shortLabel}</span>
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

      // Subtle 1px x 14px vertical hairline between consecutive inactive tabs
      const nextTab = unpinnedTabs[i + 1];
      if (
        nextTab &&
        isPlainUnpinnedAt(i + 1) &&
        tab.id !== activeTabId &&
        nextTab.id !== activeTabId &&
        dragState?.tabId !== tab.id &&
        dragState?.tabId !== nextTab.id
      ) {
        nodes.push(
          <div
            key={`sep-${tab.id}`}
            aria-hidden="true"
            className="w-px h-3.5 mb-2 bg-[var(--aether-border)] shrink-0"
          />
        );
      }

      i++;
    }
    return nodes;
  }, [
    isHorizontal,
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

  const dragCleanupRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    return () => {
      dragCleanupRef.current?.();
    };
  }, []);

  const handleTitlebarMouseDown = (e: React.MouseEvent<HTMLElement>) => {
    if (e.button !== 0) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest('button, input, a, [role="tab"], [data-tab-id], .app-no-drag')) return;

    if (e.detail === 2) {
      e.preventDefault();
      dragCleanupRef.current?.();
      dragCleanupRef.current = null;
      api.window.toggleMaximize();
      return;
    }

    const startX = e.clientX;
    const startY = e.clientY;
    dragCleanupRef.current?.();

    const cleanup = () => {
      window.removeEventListener('mousemove', onMouseMove);
      window.removeEventListener('mouseup', cleanup);
      window.removeEventListener('blur', cleanup);
      if (dragCleanupRef.current === cleanup) {
        dragCleanupRef.current = null;
      }
    };

    const onMouseMove = (ev: MouseEvent) => {
      if ((ev.buttons & 1) !== 1) {
        cleanup();
        return;
      }
      if (Math.hypot(ev.clientX - startX, ev.clientY - startY) >= 4) {
        cleanup();
        startWindowDrag();
      }
    };

    dragCleanupRef.current = cleanup;
    window.addEventListener('mousemove', onMouseMove);
    window.addEventListener('mouseup', cleanup);
    window.addEventListener('blur', cleanup);
  };

  // Only Floating Deck ('classic') horizontal mode uses the separate 40px Titlebar row
  if (!isHorizontal || (settings.chromeStyle ?? 'island') !== 'classic') {
    return null;
  }

  const hoveredTab = hoverInfo ? tabs.find((tab) => tab.id === hoverInfo.tabId) ?? null : null;

  return (
    <header
      onMouseDown={handleTitlebarMouseDown}
      className="aether-titlebar relative app-drag flex items-center h-[40px] pl-2 pr-0 bg-chrome-bg select-none shrink-0 gap-1.5"
    >
      {/* Bottom 1px hairline behind the tab strip so active tab fuses seamlessly into Toolbar */}
      <div
        aria-hidden="true"
        className="pointer-events-none absolute inset-x-0 bottom-0 h-px bg-[var(--aether-border)] z-0"
      />

      {/* Workspace / Container Switcher Pill */}
      <button
        type="button"
        aria-label={t('workspace.title')}
        onClick={() =>
          setActivePopover(activePopover === 'workspace' ? 'none' : 'workspace')
        }
        className={`app-no-drag relative z-10 flex items-center gap-1.5 h-[28px] px-2.5 rounded-lg border text-[12px] font-medium shrink-0 transition-[background-color,border-color,color] ${
          activePopover === 'workspace'
            ? 'bg-accent-soft border-accent text-accent'
            : 'bg-chrome-surface/85 border-chrome text-chrome hover:bg-chrome-elevated hover:border-chrome-strong'
        }`}
      >
        <span
          className="w-2 h-2 rounded-full shrink-0 shadow-sm"
          style={{ backgroundColor: workspaceColorHex }}
        />
        <span className="text-chrome-secondary">
          {renderWorkspaceIcon(activeWorkspace?.icon ?? 'globe')}
        </span>
        <span className="max-w-[92px] truncate font-medium">
          {getLocalizedWorkspaceName(activeWorkspace, t)}
        </span>
        <ChevronDown className="w-3 h-3 text-chrome-muted" />
      </button>

      {/* Private Mode Badge */}
      {activeWorkspace?.isPrivate && (
        <span className="app-no-drag relative z-10 flex items-center gap-1 h-5 px-2 rounded-full bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)] border border-violet-500/40 text-[10px] font-semibold shrink-0">
          <Shield className="w-3 h-3" />
          {t('tabs.privateBadge')}
        </span>
      )}

      {/* Seamless Horizontal Tab Strip (+ button inside tabStripRef immediately after last tab, sticky-right on overflow) */}
      <div className="relative z-10 flex items-end flex-1 min-w-0 h-full gap-0.5">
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
            className="app-no-drag btn-ghost w-6 h-[calc(var(--aether-tab-h,32px)-5px)] mb-[2px] shrink-0"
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
          className={`relative flex items-end gap-0.5 min-w-0 flex-1 h-full overflow-x-auto no-scrollbar px-1 rounded-lg transition-colors ${
            externalDropPreview.active
              ? 'ring-2 ring-inset ring-accent bg-accent-soft/50'
              : ''
          }`}
        >
          {externalDropPreview.active && (
            <div
              aria-hidden="true"
              className="pointer-events-none absolute top-1 bottom-1 w-0.5 bg-accent rounded-full shadow-[0_0_8px_var(--aether-accent)] z-40"
              style={{
                left: `calc(${Math.max(0.02, Math.min(0.98, externalDropPreview.ratio ?? 0.5)) * 100}%)`,
              }}
            />
          )}
          {pinnedTabs.map((tab, pIdx) => {
            const nextPinned = pinnedTabs[pIdx + 1];
            const showPinnedSep =
              nextPinned &&
              tab.id !== activeTabId &&
              nextPinned.id !== activeTabId &&
              dragState?.tabId !== tab.id &&
              dragState?.tabId !== nextPinned.id;
            return (
              <React.Fragment key={tab.id}>
                <TabItem
                  tab={tab}
                  isActive={tab.id === activeTabId}
                  isSelected={selectedSet.has(tab.id)}
                  tabIndex={tab.id === activeTabId ? 0 : -1}
                  isInSplit={
                    splitView.enabled &&
                    (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
                  }
                  variant="horizontal"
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
                {showPinnedSep && (
                  <div
                    aria-hidden="true"
                    className="w-px h-3.5 mb-2 bg-[var(--aether-border)] shrink-0"
                  />
                )}
              </React.Fragment>
            );
          })}

          {pinnedTabs.length > 0 && unpinnedTabs.length > 0 && (
            <div className="w-px h-4 mb-2 bg-[var(--aether-border-strong)] mx-1 shrink-0" />
          )}

          {renderedHorizontalItems}

          {settings.autoTabIslands && ungroupedDomains.length > 0 && (
            <button
              type="button"
              aria-label={t('islands.regroupAll')}
              title={t('islands.regroupAll')}
              onClick={regroupAllIslands}
              className="app-no-drag btn-ghost h-[calc(var(--aether-tab-h,32px)-7px)] px-1.5 mb-[3px] text-[10px] gap-1 shrink-0"
            >
              <Layers className="w-3 h-3 text-accent" />
              <span className="hidden xl:inline">{t('islands.regroupAll')}</span>
            </button>
          )}

          {/* New Tab (+) button directly after last tab, sticky-right on overflow */}
          <button
            type="button"
            aria-label={t('tabs.newTab')}
            title={`${t('tabs.newTab')} (Ctrl+T)`}
            onClick={async () => {
              await api.tabs.create({ activate: true });
              focusOmnibox();
            }}
            className="app-no-drag sticky right-0 z-20 btn-ghost w-7 h-7 mb-[3px] ml-1 bg-chrome-bg/95 text-chrome-secondary hover:text-chrome shrink-0"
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
            className="app-no-drag btn-ghost w-6 h-[calc(var(--aether-tab-h,32px)-5px)] mb-[2px] shrink-0"
          >
            <ChevronRight className="w-3.5 h-3.5" />
          </button>
        )}
        {/* Guaranteed window drag / double-click handle even with 50+ open tabs */}
        <div className="min-w-[28px] h-full shrink-0" />
      </div>

      {/* Tab Search Trigger (Ctrl+Shift+A) */}
      <button
        type="button"
        data-tab-search-trigger="true"
        aria-label={t('tabs.searchTabs')}
        title={`${t('tabs.searchTabs')} (Ctrl+Shift+A)`}
        onClick={() =>
          setActivePopover(activePopover === 'tab-search' ? 'none' : 'tab-search')
        }
        className={`app-no-drag relative z-10 btn-ghost w-7 h-7 shrink-0 ${
          activePopover === 'tab-search'
            ? 'bg-accent-soft text-accent'
            : 'text-chrome-secondary hover:text-chrome'
        }`}
      >
        <Search className="w-3.5 h-3.5" />
      </button>

      {/* Clean Compact Native Windows Controls */}
      <div className="app-no-drag relative z-10 flex items-center h-full shrink-0 ml-0.5">
        <button
          type="button"
          aria-label={t('titlebar.minimize')}
          title={t('titlebar.minimize')}
          onClick={() => api.window.minimize()}
          className="flex items-center justify-center w-11 h-full text-chrome-secondary hover:text-chrome hover:bg-chrome-hover transition-colors"
        >
          <Minus className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          data-aether-max-button="true"
          aria-label={windowState.isMaximized ? t('titlebar.restore') : t('titlebar.maximize')}
          title={windowState.isMaximized ? t('titlebar.restore') : t('titlebar.maximize')}
          onClick={() => api.window.toggleMaximize()}
          className="flex items-center justify-center w-11 h-full text-chrome-secondary hover:text-chrome hover:bg-chrome-hover transition-colors"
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
          className="flex items-center justify-center w-11 h-full text-chrome-secondary hover:text-white hover:bg-rose-600 transition-colors"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>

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
    </header>
  );
});

Titlebar.displayName = 'Titlebar';
