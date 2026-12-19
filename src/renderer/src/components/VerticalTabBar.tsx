import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ChevronDown } from 'lucide-react';
import type { Tab, TabGroup } from '@shared/types';
import {
  useApi,
  useCapabilities,
  useOmniboxOverlay,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
} from '../store/useBrowserStore';
import { startWindowDrag } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { useTabDrag } from '../hooks/useTabDrag';
import { useWindowDragHandle } from '../hooks/useWindowDragHandle';
import {
  getGroupColorHex,
  normalizeHexColor,
  shouldReduceMotionForEco,
} from '../utils/theme';
import { PrivateModeBadge } from './chrome/PrivateModeBadge';
import {
  DEFAULT_VERTICAL_WIDTH,
  MAX_VERTICAL_WIDTH,
  MIN_VERTICAL_WIDTH,
  persistVerticalWidth,
  type VerticalTabRowSharedProps,
} from './chrome/vertical-tabs/types';
import { useVerticalTabHover } from './chrome/vertical-tabs/useVerticalTabHover';
import { useVerticalTabListState } from './chrome/vertical-tabs/useVerticalTabListState';
import { useVerticalTabResize } from './chrome/vertical-tabs/useVerticalTabResize';
import { VerticalNavButtons } from './chrome/vertical-tabs/VerticalNavButtons';
import { VerticalNowPlayingCard } from './chrome/vertical-tabs/VerticalNowPlayingCard';
import {
  VerticalRailFooter,
  VerticalRailShieldStrip,
} from './chrome/vertical-tabs/VerticalRailFooter';
import { VerticalTabScrollBody } from './chrome/vertical-tabs/VerticalTabScrollBody';
import { VerticalWorkspaceRail } from './chrome/vertical-tabs/VerticalWorkspaceRail';
import { TabDragGhost, TabHoverCard } from './TabHoverCard';
import {
  clearTabSelection,
  getLocalizedWorkspaceName,
  selectTabRange,
  toggleTabSelection,
  useSelectedTabIds,
} from './TabItem';
import { TabGroupContextMenu, type GroupContextMenuState } from './TabGroupContextMenu';

export const VerticalTabBar: React.FC = React.memo(() => {
  const api = useApi();
  const capabilities = useCapabilities();
  const { settings } = useSettingsCore();
  const {
    tabs,
    workspaceTabs,
    tabFolders,
    tabStripScope,
    lockedWorkspaceIds,
    activeTab,
    activeTabId,
    tabGroups,
    workspaces,
    activeWorkspace,
    activeWorkspaceId,
    splitView,
    openInternalPage,
  } = useTabsCore();
  const {
    verticalTabsCollapsed,
    setVerticalTabsCollapsed,
    activePopover,
    setActivePopover,
    tabContextMenu,
    setTabContextMenu,
    focusOmnibox,
    closeAllOverlays,
    invalidateCutouts,
  } = useOverlayCore();
  const { omniboxDropdownOpen } = useOmniboxOverlay();
  const selectedTabIds = useSelectedTabIds();
  const { t } = useI18n();

  const listRef = useRef<HTMLDivElement>(null);
  const filterInputRef = useRef<HTMLInputElement>(null);
  const activeTabIdRef = useRef(activeTabId);
  activeTabIdRef.current = activeTabId;
  const userToggledRef = useRef(false);

  const ecoReducedMotion = shouldReduceMotionForEco(settings.eco?.mode);
  const [filter, setFilter] = useState('');
  const [filterOpen, setFilterOpen] = useState(false);
  const [groupContextMenu, setGroupContextMenu] = useState<GroupContextMenuState | null>(null);
  const [externalDropPreview, setExternalDropPreview] = useState<{
    active: boolean;
    ratio?: number;
  }>({ active: false });

  const syncInsetsAndCutouts = useCallback(() => {
    window.dispatchEvent(new CustomEvent('aether:sync-insets'));
    invalidateCutouts?.();
  }, [invalidateCutouts]);

  const { widthPx, setWidthPx, isResizing, handleResizePointerDown } = useVerticalTabResize({
    verticalTabsCollapsed,
    onResizeCommitted: syncInsetsAndCutouts,
  });

  useEffect(() => {
    if (typeof window === 'undefined') return;
    window.dispatchEvent(new CustomEvent('aether:sync-insets'));
  }, [widthPx, verticalTabsCollapsed]);

  useEffect(() => api.on.tabDropPreview((payload) => setExternalDropPreview(payload)), [api]);

  useEffect(() => {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return;
    const mq = window.matchMedia('(max-width: 899px)');
    const sync = (matches: boolean) => {
      if (matches) setVerticalTabsCollapsed(true);
      else if (!userToggledRef.current) setVerticalTabsCollapsed(false);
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

  const isDraggingRef = useRef(false);
  isDraggingRef.current = Boolean(dragState);
  const { hoverInfo, handleHoverStart, handleHoverEnd } = useVerticalTabHover({
    listRef,
    suppressed: Boolean(
      dragState ||
        activePopover !== 'none' ||
        tabContextMenu !== null ||
        groupContextMenu !== null ||
        omniboxDropdownOpen
    ),
    lastDragEndedAtRef,
    isDraggingRef,
  });

  const listState = useVerticalTabListState({
    tabs,
    workspaceTabs,
    tabFolders,
    tabStripScope,
    settingsTabStripScope: settings.tabStripScope,
    lockedWorkspaceIds,
    tabGroups,
    workspaces,
    activeWorkspace,
    activeWorkspaceId,
    activeTabId,
    autoTabIslands: settings.autoTabIslands,
    filter,
    verticalTabsCollapsed,
    ecoReducedMotion,
    listRef,
  });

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
      if (e.shiftKey) selectTabRange(listState.allVisibleTabIds, tab.id, activeTabIdRef.current);
      else if (e.ctrlKey || e.metaKey) toggleTabSelection(tab.id, activeTabIdRef.current);
    },
    [listState.allVisibleTabIds]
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
  const handleOpenGroupContextMenu = useCallback(
    (group: TabGroup, x: number, y: number) => {
      setTabContextMenu(null);
      setGroupContextMenu({ group, x, y });
    },
    [setTabContextMenu]
  );

  const sharedRowProps = useMemo<VerticalTabRowSharedProps>(
    () => ({
      activeTabId,
      selectedSet,
      focusableTabId: listState.focusableTabId,
      splitView,
      verticalTabsCollapsed,
      ecoReducedMotion,
      workspaceColorById: listState.workspaceColorById,
      isUnifiedStrip: listState.isUnifiedStrip,
      dragState,
      onActivate: handleActivate,
      onMultiSelect: handleMultiSelect,
      onClose: handleClose,
      onToggleMute: handleToggleMute,
      onContextMenu: handleContextMenu,
      onPointerDownTab: handleTabPointerDown,
      onHoverStart: handleHoverStart,
      onHoverEnd: handleHoverEnd,
    }),
    [
      activeTabId,
      selectedSet,
      listState.focusableTabId,
      listState.workspaceColorById,
      listState.isUnifiedStrip,
      splitView,
      verticalTabsCollapsed,
      ecoReducedMotion,
      dragState,
      handleActivate,
      handleMultiSelect,
      handleClose,
      handleToggleMute,
      handleContextMenu,
      handleTabPointerDown,
      handleHoverStart,
      handleHoverEnd,
    ]
  );

  const framedCanvas = settings.framedCanvas ?? true;
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const isNarrowWidth = widthPx < 220;
  const hoveredTab = hoverInfo ? tabs.find((tab) => tab.id === hoverInfo.tabId) ?? null : null;
  const isClassicVertical =
    (settings.chromeStyle ?? 'island') === 'classic' && settings.tabLayout === 'vertical';
  const handleHeaderMouseDown = useWindowDragHandle({
    onToggleMaximize: () => api.window.toggleMaximize(),
    tabId: activeTabId ?? undefined,
    disabled: isClassicVertical,
  });

  const commitWidth = (nextWidth: number) => {
    setWidthPx(nextWidth);
    persistVerticalWidth(nextWidth);
    syncInsetsAndCutouts();
  };

  return (
    <aside
      style={!verticalTabsCollapsed ? { width: `${widthPx}px` } : undefined}
      className={`relative flex flex-col shrink-0 select-none ${
        framedCanvas
          ? `rounded-r-lg border border-chrome ${ecoReducedMotion ? 'bg-chrome-bg surface-specular' : 'aether-glass'}`
          : `${ecoReducedMotion ? 'bg-chrome-bg' : 'aether-glass'} border-t border-e border-chrome`
      } ${verticalTabsCollapsed ? 'w-14' : ''}`}
    >
      <div
        onMouseDown={isClassicVertical ? undefined : handleHeaderMouseDown}
        className={`flex items-center gap-1 h-[36px] border-b border-chrome shrink-0 ${
          isClassicVertical && !verticalTabsCollapsed ? 'justify-end' : 'justify-between'
        } ${isNarrowWidth && !verticalTabsCollapsed ? 'px-2' : 'px-2.5'}`}
      >
        <VerticalNavButtons
          activeTab={activeTab}
          activeTabId={activeTabId}
          verticalTabsCollapsed={verticalTabsCollapsed}
          isClassicVertical={isClassicVertical}
          isPrivateMode={isPrivateMode}
          filter={filter}
          filterOpen={filterOpen}
          activePopover={activePopover}
          sidebarAutoHide={Boolean(settings.sidebarAutoHide)}
          onToggleFilter={() => {
            if (filterOpen || filter.trim()) {
              setFilter('');
              setFilterOpen(false);
            } else {
              setFilterOpen(true);
              window.requestAnimationFrame(() => filterInputRef.current?.focus());
            }
          }}
          onToggleCollapse={() => {
            userToggledRef.current = true;
            setVerticalTabsCollapsed(!verticalTabsCollapsed);
          }}
          onToggleTabSearch={() =>
            setActivePopover(activePopover === 'tab-search' ? 'none' : 'tab-search')
          }
        />
      </div>

      {!verticalTabsCollapsed && (
        <div className={`${isNarrowWidth ? 'px-2' : 'px-2.5'} pt-2 space-y-1.5 relative z-30`}>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              aria-label={t('workspace.title')}
              title={t('workspace.title')}
              aria-expanded={activePopover === 'workspace'}
              data-popover-trigger="workspace"
              onWheel={listState.cycleWorkspaceByWheel}
              onClick={() => setActivePopover(activePopover === 'workspace' ? 'none' : 'workspace')}
              className={`surface-specular flex items-center gap-2 flex-1 min-w-0 h-7 px-2.5 rounded-lg border text-[11.5px] font-semibold transition-[background-color,border-color,color,transform] active:scale-[0.985] ${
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
                    : '#2563eb',
                }}
              />
              <span className="truncate flex-1 text-start">
                {getLocalizedWorkspaceName(activeWorkspace, t)}
              </span>
              <ChevronDown className="w-3 h-3 text-chrome-muted shrink-0" />
            </button>
            {isPrivateMode && <PrivateModeBadge align="start" />}
          </div>
          <VerticalWorkspaceRail
            workspaces={workspaces}
            activeWorkspaceId={activeWorkspaceId}
            isNarrowWidth={isNarrowWidth}
            filter={filter}
            filterOpen={filterOpen}
            filterInputRef={filterInputRef}
            onCycleWorkspaceByWheel={listState.cycleWorkspaceByWheel}
            onFilterChange={setFilter}
            onCloseFilter={() => {
              setFilter('');
              setFilterOpen(false);
            }}
          />
        </div>
      )}

      <VerticalTabScrollBody
        listRef={listRef}
        verticalTabsCollapsed={verticalTabsCollapsed}
        externalDropPreview={externalDropPreview}
        filter={filter}
        autoTabIslands={settings.autoTabIslands}
        ungroupedDomains={listState.ungroupedDomains}
        onRegroupAllIslands={listState.regroupAllIslands}
        tabs={tabs}
        filteredTabs={listState.filteredTabs}
        baseTabCount={listState.baseStripTabs.length}
        essentialsTabs={listState.essentialsTabs}
        pinnedTabs={listState.pinnedTabs}
        pinnedIds={listState.pinnedIds}
        essentialsAndTodayEnabled={Boolean(capabilities.essentialsAndTodayEnabled)}
        nestedAndLiveFoldersEnabled={Boolean(capabilities.nestedAndLiveFoldersEnabled)}
        todayAutoArchiveHours={settings.todayAutoArchiveHours ?? 24}
        folderTree={listState.folderTree}
        workspaceFoldersCount={listState.workspaceFoldersCount}
        verticalUnpinnedEntries={listState.verticalUnpinnedEntries}
        visibleUnpinnedIds={listState.visibleUnpinnedIds}
        collapsedDomains={listState.collapsedDomains}
        splitView={splitView}
        activeWorkspace={activeWorkspace}
        activeWorkspaceId={activeWorkspaceId}
        activeTabId={activeTabId}
        isNarrowWidth={isNarrowWidth}
        shared={sharedRowProps}
        onToggleIslandCollapsed={listState.toggleIslandCollapsed}
        onUngroupIslandDomain={listState.ungroupIslandDomain}
        onOpenGroupContextMenu={handleOpenGroupContextMenu}
        onNewTab={async () => {
          await api.tabs.create({ activate: true });
          focusOmnibox();
        }}
      />

      {listState.nowPlayingTab && (
        <VerticalNowPlayingCard
          nowPlayingTab={listState.nowPlayingTab}
          verticalTabsCollapsed={verticalTabsCollapsed}
          isMediaPopoverOpen={activePopover === 'media'}
          onToggleMediaPopover={() =>
            setActivePopover(activePopover === 'media' ? 'none' : 'media')
          }
          onActivateTab={handleActivate}
          onToggleMute={handleToggleMute}
        />
      )}

      {!verticalTabsCollapsed && <VerticalRailShieldStrip />}
      <VerticalRailFooter
        verticalTabsCollapsed={verticalTabsCollapsed}
        isNarrowWidth={isNarrowWidth}
        hibernatedCount={listState.hibernatedCount}
        onOpenSettings={() => openInternalPage('settings')}
      />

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
            commitWidth(nextWidth);
          }}
          onDoubleClick={() => commitWidth(DEFAULT_VERTICAL_WIDTH)}
          onPointerDown={handleResizePointerDown}
          className={`absolute top-2 bottom-2 -end-[3px] w-[6px] rounded-full cursor-col-resize z-20 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:bg-accent/65 ${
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
    </aside>
  );
});

VerticalTabBar.displayName = 'VerticalTabBar';
