import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ChevronDown, ChevronLeft, ChevronRight, Layers, Plus, X } from 'lucide-react';
import type { Tab, TabGroup } from '@shared/types';
import {
  useApi,
  useOmniboxOverlay,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
} from '../../store/useBrowserStore';
import {
  getIslandColor,
  getTabIslandKey,
  getVisibleTabStripTabs,
  useTabIslands,
} from '../../store/tabIslands';
import { startWindowDrag } from '../../services/aetherClient';
import { useI18n } from '../../i18n';
import { getTabDragTransformStyle, useTabDrag } from '../../hooks/useTabDrag';
import {
  getGroupColorHex,
  normalizeHexColor,
  shouldReduceMotionForEco,
} from '../../utils/theme';
import { TabDragGhost, TabHoverCard } from '../TabHoverCard';
import {
  clearTabSelection,
  pruneTabSelection,
  selectTabRange,
  TabItem,
  toggleTabSelection,
  useSelectedTabIds,
} from '../TabItem';
import { TabGroupContextMenu, type GroupContextMenuState } from '../TabGroupContextMenu';

export interface HorizontalTabStripProps {
  /** Render floating capsule tabs (`UnifiedIslandBar`) vs connected deck tabs (`Titlebar`). */
  capsule?: boolean;
  className?: string;
}

/**
 * Shared horizontal tab strip with pinned tabs, manual groups, domain islands,
 * drag-reorder/detach, scroll chevrons, hover preview cards, and keyboard roving tabIndex.
 */
export const HorizontalTabStrip: React.FC<HorizontalTabStripProps> = React.memo(
  ({ capsule = false, className = '' }) => {
    const api = useApi();
    const { settings } = useSettingsCore();
    const {
      tabs,
      workspaceTabs,
      tabStripScope,
      lockedWorkspaceIds,
      activeTabId,
      tabGroups,
      workspaces,
      activeWorkspace,
      activeWorkspaceId,
      splitView,
    } = useTabsCore();
    const {
      activePopover,
      setActivePopover,
      tabContextMenu,
      setTabContextMenu,
      focusOmnibox,
      closeAllOverlays,
    } = useOverlayCore();
    const { omniboxDropdownOpen } = useOmniboxOverlay();
    const selectedTabIds = useSelectedTabIds();
    const { t } = useI18n();

    const tabStripRef = useRef<HTMLDivElement>(null);
    const activeTabIdRef = useRef(activeTabId);
    activeTabIdRef.current = activeTabId;
    const ecoReducedMotion = shouldReduceMotionForEco(settings.eco?.mode);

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

    useEffect(() => clearHoverTimer, [clearHoverTimer]);

    const effectiveScope =
      settings.tabStripScope === 'unified' || tabStripScope === 'unified'
        ? 'unified'
        : 'workspace';
    const lockedIdSet = useMemo(
      () => new Set(lockedWorkspaceIds ?? []),
      [lockedWorkspaceIds]
    );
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
      ? normalizeHexColor(activeWorkspace.accentOverride) ?? getGroupColorHex(activeWorkspace.color)
      : '#2563eb';
    const workspaceColorById = useMemo(() => {
      const map = new Map<string, string>();
      for (const ws of workspaces) {
        map.set(ws.id, normalizeHexColor(ws.accentOverride) ?? getGroupColorHex(ws.color));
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
      const canLeft = el.scrollLeft > 4;
      const canRight = el.scrollLeft + el.clientWidth < el.scrollWidth - 4;
      setScrollState((prev) =>
        prev.canLeft === canLeft && prev.canRight === canRight ? prev : { canLeft, canRight }
      );
    }, []);

    const groupMap = useMemo(() => {
      const map = new Map<string, TabGroup>();
      for (const g of tabGroups) {
        if (g.workspaceId === activeWorkspaceId) map.set(g.id, g);
      }
      return map;
    }, [tabGroups, activeWorkspaceId]);

    const pinnedTabs = useMemo(() => stripTabs.filter((tab) => tab.isPinned), [stripTabs]);
    const unpinnedTabs = useMemo(
      () => stripTabs.filter((tab) => !tab.isPinned),
      [stripTabs]
    );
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
      visibleUnpinnedIds,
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

    const renderedHorizontalItems = useMemo(() => {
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
          let j = i + 1;
          while (j < unpinnedTabs.length && unpinnedTabs[j]?.groupId === grp.id) {
            j++;
          }
          const segmentTabs = unpinnedTabs.slice(i, j);
          if (grp.collapsed) {
            if (!seenGroups.has(grp.id)) {
              seenGroups.add(grp.id);
              const count = unpinnedTabs.filter((x) => x.groupId === grp.id).length;
              nodes.push(
                <button
                  key={`grp-${grp.id}-${i}`}
                  type="button"
                  aria-expanded={false}
                  onClick={() => api.groups.update(grp.id, { collapsed: false })}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    setTabContextMenu(null);
                    setGroupContextMenu({ group: grp, x: e.clientX, y: e.clientY });
                  }}
                  className={`app-no-drag flex items-center gap-1.5 h-[calc(var(--aether-tab-h,34px)-8px)] px-2 rounded-[8px] border text-[11px] font-semibold text-chrome shrink-0 hover:opacity-90 ${
                    capsule
                      ? 'transition-[opacity,transform] active:scale-[0.97]'
                      : 'mb-[4px] transition-opacity'
                  }`}
                  style={{
                    backgroundColor: `${hex}24`,
                    borderColor: `${hex}4d`,
                  }}
                  title={`${grp.name} (${count})`}
                >
                  <span
                    aria-hidden="true"
                    className="w-2 h-2 rounded-full shrink-0"
                    style={{ backgroundColor: hex }}
                  />
                  <ChevronRight className="w-3 h-3 text-chrome-muted" />
                  <span className={`${capsule ? 'max-w-[84px]' : 'max-w-[96px]'} truncate`}>
                    {grp.name}
                  </span>
                  <span className="px-1.5 py-0.5 rounded-md bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))]/85 text-chrome-muted font-mono text-[11px] tabular-nums">
                    {count}
                  </span>
                </button>
              );
            }
            i = j;
            continue;
          }

          const totalGroupCount = unpinnedTabs.filter((x) => x.groupId === grp.id).length;
          const isContinuation = seenGroups.has(grp.id);
          seenGroups.add(grp.id);
          const firstSegmentTabId = segmentTabs[0]?.id;
          const groupHeaderDragStyle =
            dragState &&
            !dragState.tab.isPinned &&
            !dragState.isDetaching &&
            firstSegmentTabId &&
            dragState.tabId !== firstSegmentTabId
              ? getTabDragTransformStyle(
                  dragState,
                  firstSegmentTabId,
                  false,
                  'horizontal',
                  visibleUnpinnedIds
                )
              : undefined;

          nodes.push(
            <button
              key={`grp-${grp.id}-${i}`}
              type="button"
              aria-expanded={true}
              onClick={() => api.groups.update(grp.id, { collapsed: true })}
              onContextMenu={(e) => {
                e.preventDefault();
                e.stopPropagation();
                setTabContextMenu(null);
                setGroupContextMenu({ group: grp, x: e.clientX, y: e.clientY });
              }}
              className={`app-no-drag flex items-center gap-1.5 h-[calc(var(--aether-tab-h,34px)-8px)] px-2 rounded-[8px] border text-[11px] font-semibold text-chrome shrink-0 hover:opacity-90 ${
                capsule
                  ? 'transition-[opacity,transform] active:scale-[0.97]'
                  : 'mb-[4px] transition-opacity'
              }`}
              style={{
                backgroundColor: `${hex}24`,
                borderColor: `${hex}4d`,
                ...groupHeaderDragStyle,
              }}
              title={`${grp.name} (${totalGroupCount})`}
            >
              <span
                aria-hidden="true"
                className="w-2 h-2 rounded-full shrink-0"
                style={{ backgroundColor: hex }}
              />
              <ChevronDown className="w-3 h-3 text-chrome-muted" />
              <span className={`${capsule ? 'max-w-[84px]' : 'max-w-[96px]'} truncate`}>
                {grp.name}
              </span>
              {isContinuation && (
                <span className="px-1.5 py-0.5 rounded-md bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))]/85 text-chrome-muted font-mono text-[11px] tabular-nums">
                  {segmentTabs.length}
                </span>
              )}
            </button>
          );

          for (const segTab of segmentTabs) {
            nodes.push(
              <TabItem
                key={segTab.id}
                tab={segTab}
                isActive={segTab.id === activeTabId}
                isSelected={selectedSet.has(segTab.id)}
                tabIndex={segTab.id === focusableTabId ? 0 : -1}
                isInSplit={
                  splitView.enabled &&
                  (splitView.leftTabId === segTab.id || splitView.rightTabId === segTab.id)
                }
                variant="horizontal"
                capsule={capsule}
                reducedMotion={ecoReducedMotion}
                groupColorHex={hex}
                workspaceColorHex={workspaceColorById.get(segTab.workspaceId) ?? workspaceColorHex}
                unifiedMode={isUnifiedStrip}
                onActivate={handleActivate}
                onMultiSelect={handleMultiSelect}
                onClose={handleClose}
                onToggleMute={handleToggleMute}
                onContextMenu={handleContextMenu}
                onPointerDownTab={handleTabPointerDown}
                isDragging={dragState?.tabId === segTab.id}
                isDetaching={dragState?.tabId === segTab.id && dragState.isDetaching}
                dragStyle={getTabDragTransformStyle(
                  dragState,
                  segTab.id,
                  segTab.isPinned,
                  'horizontal',
                  visibleUnpinnedIds
                )}
                dropIndicator={null}
                onHoverStart={handleHoverStart}
                onHoverEnd={handleHoverEnd}
              />
            );
          }
          i = j;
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
            const firstIslandTabId = !isCollapsed ? islandTabs[0]?.id : undefined;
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
                    'horizontal',
                    visibleUnpinnedIds
                  )
                : undefined;

            nodes.push(
              <div
                key={islandId}
                role="group"
                aria-label={islandKey}
                className={`relative flex gap-0.5 px-1 shrink-0 ${
                  capsule
                    ? 'items-center py-0.5 rounded-xl border'
                    : 'items-end pt-0.5 rounded-t-xl border-x border-t border-transparent'
                }`}
                style={{
                  backgroundColor: `${colorHex}14`,
                  borderColor: `${colorHex}45`,
                }}
              >
                {!capsule && (
                  <span
                    aria-hidden="true"
                    className="pointer-events-none absolute top-0 left-2.5 right-2.5 h-[2px] rounded-full opacity-90"
                    style={{ backgroundColor: colorHex }}
                  />
                )}
                <div
                  className={`app-no-drag flex items-center gap-0.5 h-[calc(var(--aether-tab-h,34px)-8px)] pl-1.5 pr-1 rounded-[8px] text-[11px] font-semibold shrink-0 border text-chrome ${
                    capsule ? '' : 'mb-[4px]'
                  }`}
                  style={{
                    backgroundColor: `${colorHex}24`,
                    borderColor: `${colorHex}4d`,
                    ...islandHeaderDragStyle,
                  }}
                >
                  <button
                    type="button"
                    aria-expanded={!isCollapsed}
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
                    <span
                      className={`${capsule ? 'max-w-[58px]' : 'max-w-[64px]'} truncate capitalize`}
                    >
                      {shortLabel}
                    </span>
                    <span className="font-mono text-chrome-muted tabular-nums">{islandTabs.length}</span>
                  </button>
                  <button
                    type="button"
                    aria-label={t('islands.ungroup')}
                    title={t('islands.ungroup')}
                    onClick={(e) => {
                      e.stopPropagation();
                      ungroupIslandDomain(islandKey);
                    }}
                    className="p-0.5 rounded-md text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] transition-colors"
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
                      tabIndex={it.id === focusableTabId ? 0 : -1}
                      isInSplit={
                        splitView.enabled &&
                        (splitView.leftTabId === it.id || splitView.rightTabId === it.id)
                      }
                      variant="horizontal"
                      capsule={capsule}
                      reducedMotion={ecoReducedMotion}
                      islandColorHex={colorHex}
                      workspaceColorHex={workspaceColorById.get(it.workspaceId) ?? workspaceColorHex}
                      unifiedMode={isUnifiedStrip}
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
            tabIndex={tab.id === focusableTabId ? 0 : -1}
            isInSplit={
              splitView.enabled &&
              (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
            }
            variant="horizontal"
            capsule={capsule}
            reducedMotion={ecoReducedMotion}
            workspaceColorHex={workspaceColorById.get(tab.workspaceId) ?? workspaceColorHex}
            unifiedMode={isUnifiedStrip}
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

        if (!capsule) {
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
        }

        i++;
      }
      return nodes;
    }, [
      capsule,
      ecoReducedMotion,
      unpinnedTabs,
      visibleUnpinnedIds,
      groupMap,
      activeTabId,
      focusableTabId,
      selectedSet,
      splitView,
      api,
      settings.autoTabIslands,
      ungroupedDomains,
      collapsedIslands,
      toggleIslandCollapsed,
      ungroupIslandDomain,
      workspaceColorHex,
      workspaceColorById,
      isUnifiedStrip,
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
        pinnedTabs.map((tab, pIdx) => {
          const nextPinned = pinnedTabs[pIdx + 1];
          const showPinnedSep =
            !capsule &&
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
                tabIndex={tab.id === focusableTabId ? 0 : -1}
                isInSplit={
                  splitView.enabled &&
                  (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
                }
                variant="horizontal"
                capsule={capsule}
                reducedMotion={ecoReducedMotion}
                workspaceColorHex={workspaceColorById.get(tab.workspaceId) ?? workspaceColorHex}
                unifiedMode={isUnifiedStrip}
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
        }),
      [
        capsule,
        pinnedTabs,
        pinnedIds,
        activeTabId,
        focusableTabId,
        selectedSet,
        splitView,
        ecoReducedMotion,
        workspaceColorHex,
        workspaceColorById,
        isUnifiedStrip,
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

    const hoveredTab = hoverInfo ? tabs.find((tab) => tab.id === hoverInfo.tabId) ?? null : null;

    return (
      <>
        <div
          className={`relative z-10 flex flex-1 h-full ${
            capsule ? 'items-center min-w-[96px] gap-1' : 'items-end min-w-0 gap-0.5'
          } ${className}`}
        >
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
              className={`app-no-drag btn-ghost w-6 rounded-lg shrink-0 hover:bg-[var(--aether-tonal-surface-high)] ${
                capsule ? 'h-7' : 'h-[calc(var(--aether-tab-h,34px)-5px)] mb-[2px]'
              }`}
            >
              <ChevronLeft className="w-3.5 h-3.5" />
            </button>
          )}
          <div
            ref={tabStripRef}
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
            className={`relative flex min-w-0 flex-1 h-full overflow-x-auto no-scrollbar px-1 rounded-lg transition-colors ${
              capsule ? 'items-center gap-1' : 'items-end gap-0.5'
            } ${externalDropPreview.active ? 'ring-2 ring-inset ring-accent bg-accent-soft/50' : ''}`}
          >
            {externalDropPreview.active && (
              <div
                aria-hidden="true"
                className={`pointer-events-none absolute w-0.5 bg-accent rounded-full shadow-[0_0_8px_var(--aether-accent)] z-40 ${
                  capsule ? 'top-1.5 bottom-1.5' : 'top-1 bottom-1'
                }`}
                style={{
                  left: `calc(${Math.max(0.02, Math.min(0.98, externalDropPreview.ratio ?? 0.5)) * 100}%)`,
                }}
              />
            )}

            <div
              role="tablist"
              aria-orientation="horizontal"
              aria-label={t('tabs.tabListLabel')}
              onKeyDown={(e) => {
                if (
                  e.key !== 'ArrowLeft' &&
                  e.key !== 'ArrowRight' &&
                  e.key !== 'Home' &&
                  e.key !== 'End'
                ) {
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
              className={
                capsule ? 'flex items-center gap-1 shrink-0' : 'flex items-end gap-0.5 h-full shrink-0'
              }
            >
              {renderedPinnedTabs}

              {pinnedTabs.length > 0 && unpinnedTabs.length > 0 && (
                <div
                  className={`w-px h-4 bg-[var(--aether-border-strong)] shrink-0 ${
                    capsule ? 'mx-0.5' : 'mb-2 mx-1'
                  }`}
                />
              )}

              {renderedHorizontalItems}
            </div>

            {settings.autoTabIslands && ungroupedDomains.length > 0 && (
              <button
                type="button"
                aria-label={t('islands.regroupAll')}
                title={t('islands.regroupAll')}
                onClick={regroupAllIslands}
                className={`app-no-drag btn-ghost px-1.5 rounded-lg text-[11px] gap-1 shrink-0 hover:bg-[var(--aether-tonal-surface-high)] ${
                  capsule ? 'h-7' : 'h-[calc(var(--aether-tab-h,34px)-7px)] mb-[3px]'
                }`}
              >
                <Layers className="w-3 h-3 text-[var(--aether-tonal-teal)]" />
                {!capsule && <span className="hidden xl:inline">{t('islands.regroupAll')}</span>}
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
              className={`app-no-drag sticky right-0 z-20 btn-ghost w-7 h-7 rounded-lg bg-[var(--aether-tonal-surface-low)]/95 text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] shrink-0 ${
                capsule ? 'ml-0.5' : 'mb-[3px] ml-1'
              }`}
            >
              <Plus className="w-4 h-4" />
            </button>
            {capsule && (
              <button
                type="button"
                data-tab-search-trigger="true"
                aria-label={t('tabs.searchTabs')}
                aria-expanded={activePopover === 'tab-search'}
                title={`${t('tabs.searchTabs')} (Ctrl+Shift+A)`}
                onClick={() =>
                  setActivePopover(activePopover === 'tab-search' ? 'none' : 'tab-search')
                }
                className={`app-no-drag btn-ghost w-7 h-7 rounded-lg shrink-0 hover:bg-[var(--aether-tonal-surface-high)] ${
                  activePopover === 'tab-search'
                    ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                    : 'text-chrome-muted hover:text-chrome'
                }`}
              >
                <ChevronDown className="w-3.5 h-3.5" />
              </button>
            )}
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
              className={`app-no-drag btn-ghost w-6 rounded-lg shrink-0 hover:bg-[var(--aether-tonal-surface-high)] ${
                capsule ? 'h-7' : 'h-[calc(var(--aether-tab-h,34px)-5px)] mb-[2px]'
              }`}
            >
              <ChevronRight className="w-3.5 h-3.5" />
            </button>
          )}
          <div className={`${capsule ? 'min-w-[16px]' : 'min-w-[28px]'} h-full shrink-0`} />
        </div>

        {hoveredTab && hoverInfo && !dragState && (
          <TabHoverCard
            tab={hoveredTab}
            anchorRect={hoverInfo.rect}
            orientation="horizontal"
            workspace={workspaces.find((w) => w.id === hoveredTab.workspaceId) ?? null}
            isInSplit={
              splitView.enabled &&
              (splitView.leftTabId === hoveredTab.id || splitView.rightTabId === hoveredTab.id)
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
      </>
    );
  }
);

HorizontalTabStrip.displayName = 'HorizontalTabStrip';
