import React, { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import {
  MoreHorizontal,
  PanelLeftClose,
  PanelLeftDashed,
  PanelLeftOpen,
  Search,
  X,
} from 'lucide-react';
import { LAYOUT_TOKENS } from '@shared/generatedTokens';
import { resolveEffectiveShortcuts } from '@shared/shortcuts';
import type { Tab, TabGroup } from '@shared/types';
import {
  useActiveTab,
  useApi,
  useCapabilities,
  useModalOverlayState,
  useOmniboxOverlay,
  useOverlayActions,
  usePopoverState,
  useSettingsCore,
  useSidebarState,
  useTabsActions,
  useTabsList,
  useToast,
  WindowStateContext,
} from '../store/useBrowserStore';
import { startWindowDrag } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { useLatestRef } from '../hooks/useLatestRef';
import { useTabDrag, type TabDropTarget } from '../hooks/useTabDrag';
import { fireAndForgetIpc } from '../utils/ipcHelpers';
import { getSplitPaneTabIds } from '../utils/splitView';
import { shouldReduceMotionForEco } from '../utils/theme';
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
import { VerticalNowPlayingCard } from './chrome/vertical-tabs/VerticalNowPlayingCard';
import { VerticalRailFooter } from './chrome/vertical-tabs/VerticalRailFooter';
import { VerticalTabScrollBody } from './chrome/vertical-tabs/VerticalTabScrollBody';
import { VerticalWorkspaceRail } from './chrome/vertical-tabs/VerticalWorkspaceRail';
import { TabDragGhost, TabHoverCard } from './TabHoverCard';
import {
  clearTabSelection,
  selectTabRange,
  toggleTabSelection,
  useSelectedTabIds,
} from './TabItem';
import { TabGroupContextMenu, type GroupContextMenuState } from './TabGroupContextMenu';

export const VerticalTabBar: React.FC = React.memo(() => {
  const api = useApi();
  const capabilities = useCapabilities();
  const { settings } = useSettingsCore();
  const windowStateCtx = useContext(WindowStateContext);
  const windowState = windowStateCtx?.windowState;
  const {
    tabs,
    workspaceTabs,
    tabFolders,
    tabStripScope,
    lockedWorkspaceIds,
    tabGroups,
    workspaces,
    activeWorkspace,
    activeWorkspaceId,
    splitView,
  } = useTabsList();
  const { activeTab, activeTabId } = useActiveTab();
  const { openInternalPage } = useTabsActions();
  const { verticalTabsCollapsed, setVerticalTabsCollapsed } = useSidebarState();
  const { activePopover, setActivePopover } = usePopoverState();
  const { tabContextMenu } = useModalOverlayState();
  const { setTabContextMenu, focusOmnibox, closeAllOverlays, invalidateCutouts } = useOverlayActions();
  const { omniboxDropdownOpen } = useOmniboxOverlay();
  const selectedTabIds = useSelectedTabIds();
  const { showToast } = useToast();
  const { t } = useI18n();

  const listRef = useRef<HTMLDivElement>(null);
  const filterInputRef = useRef<HTMLInputElement>(null);
  const activeTabIdRef = useLatestRef(activeTabId);
  const workspaceTabsRef = useLatestRef(workspaceTabs);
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
  const handleDropOnGroup = useCallback(
    async (tabId: string, groupId: string | null, dropTarget: TabDropTarget | null) => {
      try {
        await api.tabs.setGroup(tabId, groupId);
        if (dropTarget && dropTarget.targetTabId !== tabId) {
          await api.tabs.reorder(tabId, dropTarget.targetTabId, dropTarget.placeAfter);
        } else if (groupId !== null) {
          const groupMembers = workspaceTabsRef.current.filter(
            (item) => item.groupId === groupId && !item.isPinned && item.id !== tabId
          );
          const lastMember = groupMembers[groupMembers.length - 1];
          if (lastMember) {
            await api.tabs.reorder(tabId, lastMember.id, true);
          }
        }
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [api, showToast, t]
  );
  const handleDetachToWindow = useCallback(
    async (tabId: string, pos: { screenX: number; screenY: number }) => {
      await api.tabs.detachToWindow(tabId, pos);
    },
    [api]
  );
  const handleDragHoverChange = useCallback(
    (active: boolean) => {
      fireAndForgetIpc(api.tabs.dragHover(active), { label: 'VerticalTabBar.dragHover' });
    },
    [api]
  );

  const { dragState, handleTabPointerDown, lastDragEndedAtRef } = useTabDrag({
    orientation: 'vertical',
    stripRef: listRef,
    totalWindowTabCount: tabs.length,
    onReorder: handleReorder,
    onDropOnGroup: handleDropOnGroup,
    onDetachToWindow: handleDetachToWindow,
    onStartWindowDrag: startWindowDrag,
    onDragHoverChange: handleDragHoverChange,
  });

  const isDraggingRef = useLatestRef(Boolean(dragState));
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
    splitView,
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
      fireAndForgetIpc(api.tabs.activate(id), { label: 'VerticalTabBar.activateTab' });
    },
    [api, closeAllOverlays, activeTabIdRef]
  );
  const handleMultiSelect = useCallback(
    (e: React.PointerEvent<HTMLDivElement>, tab: Tab) => {
      if (e.shiftKey) selectTabRange(listState.allVisibleTabIds, tab.id, activeTabIdRef.current);
      else if (e.ctrlKey || e.metaKey) toggleTabSelection(tab.id, activeTabIdRef.current);
    },
    [listState.allVisibleTabIds, activeTabIdRef]
  );
  const handleClose = useCallback(
    (id: string) => {
      fireAndForgetIpc(api.tabs.close(id), { label: 'VerticalTabBar.closeTab' });
    },
    [api]
  );
  const handleToggleMute = useCallback(
    (id: string) => {
      fireAndForgetIpc(api.tabs.toggleMute(id), { label: 'VerticalTabBar.toggleMute' });
    },
    [api]
  );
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
  const handleCreateTabInGroup = useCallback(
    async (groupId: string) => {
      try {
        const groupMembers = workspaceTabsRef.current.filter(
          (item) => item.groupId === groupId && !item.isPinned
        );
        const lastMember = groupMembers[groupMembers.length - 1];
        const created = await api.tabs.create({
          workspaceId: activeWorkspaceId,
          groupId,
          activate: true,
        });
        if (created?.id && created.groupId !== groupId) {
          await api.tabs.setGroup(created.id, groupId);
        }
        if (created?.id && lastMember && lastMember.id !== created.id) {
          await api.tabs.reorder(created.id, lastMember.id, true);
        }
        focusOmnibox();
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [api, activeWorkspaceId, focusOmnibox, showToast, t]
  );
  const handleSplitWithTab = useCallback(
    async (tabId: string) => {
      const leftId = activeTabIdRef.current;
      if (!leftId || leftId === tabId) return;
      try {
        await api.splitView.enable(leftId, tabId);
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [api, showToast, t]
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
      onReorder: handleReorder,
      onPointerDownTab: handleTabPointerDown,
      onHoverStart: handleHoverStart,
      onHoverEnd: handleHoverEnd,
      onCreateTabInGroup: handleCreateTabInGroup,
      onSplitWithTab: handleSplitWithTab,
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
      handleReorder,
      handleTabPointerDown,
      handleHoverStart,
      handleHoverEnd,
      handleCreateTabInGroup,
      handleSplitWithTab,
    ]
  );

  const useFramedCanvas =
    (settings.framedCanvas ?? true) && !windowState?.isMaximized && !windowState?.isFullScreen;
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const isNarrowWidth = widthPx < 220;
  const tabCountByWorkspace = useMemo(() => {
    const counts = new Map<string, number>();
    for (const tab of tabs) {
      counts.set(tab.workspaceId, (counts.get(tab.workspaceId) ?? 0) + 1);
    }
    return counts;
  }, [tabs]);
  const hoveredTab = hoverInfo ? tabs.find((tab) => tab.id === hoverInfo.tabId) ?? null : null;
  const isClassicVertical =
    (settings.chromeStyle ?? 'island') === 'classic' && settings.tabLayout === 'vertical';
  const sidebarAutoHide = Boolean(settings.sidebarAutoHide);
  const tabSearchShortcut = useMemo(
    () => resolveEffectiveShortcuts(settings.shortcutOverrides)['tab.search'] || 'Ctrl+Shift+A',
    [settings.shortcutOverrides]
  );

  const commitWidth = (nextWidth: number) => {
    setWidthPx(nextWidth);
    persistVerticalWidth(nextWidth);
    syncInsetsAndCutouts();
  };

  const handleToggleFilter = () => {
    if (filterOpen || filter.trim()) {
      setFilter('');
      setFilterOpen(false);
    } else {
      setFilterOpen(true);
      window.requestAnimationFrame(() => filterInputRef.current?.focus());
    }
  };

  return (
    <aside
      style={{
        width: `${verticalTabsCollapsed ? LAYOUT_TOKENS.verticalRailCollapsedWidth : widthPx}px`,
      }}
      className={`aether-sidebar-surface relative flex flex-col min-h-0 shrink-0 select-none ${
        useFramedCanvas
          ? `rounded-ae-lg border border-chrome ${ecoReducedMotion ? 'surface-specular' : 'aether-glass'}`
          : `${ecoReducedMotion ? '' : 'aether-glass'} border-e border-chrome`
      } ${verticalTabsCollapsed ? 'w-14' : ''}`}
    >
      {/* Top Workspace Rail — anchored consistently at top in BOTH expanded & collapsed states */}
      {verticalTabsCollapsed ? (
        <div className="border-b border-chrome px-1.5 py-2 shrink-0 flex flex-col items-center gap-1.5">
          {isClassicVertical && (
            <button
              type="button"
              title={t('tabs.expandVertical')}
              aria-label={t('tabs.expandVertical')}
              aria-expanded={false}
              onClick={() => {
                userToggledRef.current = true;
                setVerticalTabsCollapsed(false);
              }}
              className="btn-ghost w-8 h-7 rounded-ae-md shrink-0 text-chrome-secondary hover:text-chrome active:scale-[0.94] transition-[background-color,color,transform] duration-ae-micro ease-ae-out"
            >
              <PanelLeftOpen className="w-4 h-4 rtl:scale-x-[-1]" strokeWidth={1.75} />
            </button>
          )}
          <div className="w-full rounded-ae-xl bg-tonal-surface border border-chrome p-1 flex flex-col items-center gap-1">
            <VerticalWorkspaceRail
              workspaces={workspaces}
              activeWorkspaceId={activeWorkspaceId}
              tabCountByWorkspace={tabCountByWorkspace}
              verticalTabsCollapsed={true}
              isNarrowWidth={isNarrowWidth}
              onCycleWorkspaceByWheel={listState.cycleWorkspaceByWheel}
            />
            <span aria-hidden="true" className="w-5 h-px bg-[var(--aether-border)] shrink-0" />
            <button
              type="button"
              data-popover-trigger="workspace"
              aria-label={t('workspace.title')}
              aria-expanded={activePopover === 'workspace'}
              title={t('workspace.title')}
              onClick={() =>
                setActivePopover(activePopover === 'workspace' ? 'none' : 'workspace')
              }
              className={`w-8 h-6 rounded-ae-md shrink-0 inline-flex items-center justify-center transition-[background-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.94] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent ${
                activePopover === 'workspace'
                  ? 'bg-accent-soft text-accent'
                  : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
              }`}
            >
              <MoreHorizontal className="w-3.5 h-3.5" strokeWidth={1.75} />
            </button>
          </div>
          <button
            type="button"
            data-tab-search-trigger="true"
            aria-label={t('tabs.searchTabs')}
            aria-expanded={activePopover === 'tab-search'}
            title={`${t('tabs.searchTabs')} (${tabSearchShortcut})`}
            onClick={() =>
              setActivePopover(activePopover === 'tab-search' ? 'none' : 'tab-search')
            }
            className={`btn-ghost w-8 h-7 rounded-ae-md shrink-0 active:scale-[0.94] transition-[background-color,color,transform] duration-ae-micro ease-ae-out ${
              activePopover === 'tab-search'
                ? 'bg-accent-soft text-accent'
                : 'text-chrome-secondary hover:text-chrome'
            }`}
          >
            <Search className="w-3.5 h-3.5" strokeWidth={1.75} />
          </button>
          {isPrivateMode && <PrivateModeBadge variant="compact" align="start" />}
        </div>
      ) : (
        <div
          className={`${isNarrowWidth ? 'px-1.5' : 'px-2.5'} pt-2 pb-1.5 space-y-1.5 relative shrink-0`}
        >
          <div className="rounded-ae-lg bg-tonal-surface p-0.5 flex items-center gap-0.5">
            <VerticalWorkspaceRail
              workspaces={workspaces}
              activeWorkspaceId={activeWorkspaceId}
              tabCountByWorkspace={tabCountByWorkspace}
              verticalTabsCollapsed={false}
              isNarrowWidth={isNarrowWidth}
              onCycleWorkspaceByWheel={listState.cycleWorkspaceByWheel}
            />
            <span aria-hidden="true" className="h-4 w-px bg-[var(--aether-border)] shrink-0 mx-0.5" />
            <button
              type="button"
              data-tab-search-trigger="true"
              aria-label={t('tabs.filterTabs')}
              aria-expanded={filterOpen || filter.trim().length > 0}
              title={t('tabs.filterTabs')}
              onClick={handleToggleFilter}
              className={`w-7 h-7 rounded-ae-md shrink-0 inline-flex items-center justify-center transition-[background-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.94] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent ${
                filterOpen || filter.trim()
                  ? 'bg-accent-soft text-accent'
                  : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
              }`}
            >
              <Search className="w-3.5 h-3.5" strokeWidth={1.75} />
            </button>
            {!isClassicVertical && (
              <button
                type="button"
                aria-label={t('compact.autoHideSidebar')}
                aria-pressed={sidebarAutoHide}
                title={t('compact.autoHideSidebarDesc')}
                onClick={() =>
                  fireAndForgetIpc(api.settings.update({ sidebarAutoHide: !sidebarAutoHide }), {
                    label: 'VerticalTabBar.toggleAutoHide',
                  })
                }
                className={`w-7 h-7 rounded-ae-md shrink-0 inline-flex items-center justify-center transition-[background-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.94] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent ${
                  sidebarAutoHide
                    ? 'bg-accent-soft text-accent'
                    : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
                }`}
              >
                <PanelLeftDashed className="w-3.5 h-3.5 rtl:scale-x-[-1]" strokeWidth={1.75} />
              </button>
            )}
            {isClassicVertical && (
              <button
                type="button"
                title={t('tabs.collapseVertical')}
                aria-label={t('tabs.collapseVertical')}
                aria-expanded={true}
                onClick={() => {
                  userToggledRef.current = true;
                  setVerticalTabsCollapsed(true);
                }}
                className="w-7 h-7 rounded-ae-md shrink-0 inline-flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-[background-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.94] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
              >
                <PanelLeftClose className="w-3.5 h-3.5 rtl:scale-x-[-1]" strokeWidth={1.75} />
              </button>
            )}
            <button
              type="button"
              data-popover-trigger="workspace"
              aria-label={t('workspace.title')}
              aria-expanded={activePopover === 'workspace'}
              title={t('workspace.title')}
              onClick={() =>
                setActivePopover(activePopover === 'workspace' ? 'none' : 'workspace')
              }
              className={`w-7 h-7 rounded-ae-md shrink-0 inline-flex items-center justify-center transition-[background-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.94] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent ${
                activePopover === 'workspace'
                  ? 'bg-accent-soft text-accent'
                  : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
              }`}
            >
              <MoreHorizontal className="w-3.5 h-3.5" strokeWidth={1.75} />
            </button>
          </div>
          {isPrivateMode && (
            <div className="flex items-center">
              <PrivateModeBadge align="start" />
            </div>
          )}
          {(filterOpen || filter.trim().length > 0) && (
            <div className="flex items-center gap-1.5 h-7 px-2.5 rounded-ae-md bg-tonal-tile border border-chrome focus-within:border-accent focus-within:bg-tonal-surface-lowest focus-within:shadow-ae-focus transition-[border-color,background-color,box-shadow] duration-ae-micro ease-ae-out">
              <Search className="w-3 h-3 text-chrome-muted shrink-0" strokeWidth={1.75} />
              <input
                ref={filterInputRef}
                value={filter}
                onChange={(e) => setFilter(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Escape') {
                    e.stopPropagation();
                    setFilter('');
                    setFilterOpen(false);
                  }
                }}
                placeholder={t('tabs.filterTabs')}
                aria-label={t('tabs.filterTabs')}
                className="w-full bg-transparent text-micro text-chrome focus-visible:outline-none placeholder:text-chrome-muted"
              />
              <button
                type="button"
                aria-label={t('common.clear')}
                title={t('common.clear')}
                onClick={() => {
                  setFilter('');
                  setFilterOpen(false);
                }}
                className="w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-ae-xs text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0"
              >
                <X className="w-3 h-3" strokeWidth={1.75} />
              </button>
            </div>
          )}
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
        filteredTabs={listState.filteredTabs}
        todayTabCount={listState.todayTabCount}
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
        pairedSplitTabs={listState.pairedSplitTabs}
        splitView={splitView}
        activeWorkspace={activeWorkspace}
        activeWorkspaceId={activeWorkspaceId}
        activeTab={activeTab}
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
          isNarrowWidth={isNarrowWidth}
          ecoReducedMotion={ecoReducedMotion}
          isMediaPopoverOpen={activePopover === 'media'}
          onToggleMediaPopover={() =>
            setActivePopover(activePopover === 'media' ? 'none' : 'media')
          }
          onActivateTab={handleActivate}
          onToggleMute={handleToggleMute}
        />
      )}

      <VerticalRailFooter
        verticalTabsCollapsed={verticalTabsCollapsed}
        isNarrowWidth={isNarrowWidth}
        hibernatedCount={listState.hibernatedCount}
        activePopover={activePopover}
        onToggleShield={() =>
          setActivePopover(activePopover === 'shield' ? 'none' : 'shield')
        }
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
            const isRtl = typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
            const delta = isRtl ? -12 : 12;
            let nextWidth: number | null = null;
            if (e.key === 'ArrowLeft') {
              nextWidth = Math.max(MIN_VERTICAL_WIDTH, Math.min(MAX_VERTICAL_WIDTH, widthPx - delta));
            } else if (e.key === 'ArrowRight') {
              nextWidth = Math.max(MIN_VERTICAL_WIDTH, Math.min(MAX_VERTICAL_WIDTH, widthPx + delta));
            } else if (e.key === 'Home') nextWidth = MIN_VERTICAL_WIDTH;
            else if (e.key === 'End') nextWidth = MAX_VERTICAL_WIDTH;
            if (nextWidth === null) return;
            e.preventDefault();
            commitWidth(nextWidth);
          }}
          onDoubleClick={() => commitWidth(DEFAULT_VERTICAL_WIDTH)}
          onPointerDown={handleResizePointerDown}
          className="group/resize absolute top-2 bottom-2 -end-[5px] w-2.5 flex items-center justify-center cursor-col-resize z-chromeOverlay focus-visible:outline-none"
        >
          <span
            aria-hidden="true"
            className={`w-[2px] h-full rounded-full transition-colors duration-ae-micro ease-ae-out group-focus-visible/resize:bg-accent/70 ${
              isResizing ? 'bg-accent/70' : 'bg-transparent group-hover/resize:bg-accent/45'
            }`}
          />
        </div>
      )}

      {hoveredTab && hoverInfo && !dragState && (
        <TabHoverCard
          tab={hoveredTab}
          anchorRect={hoverInfo.rect}
          orientation="vertical"
          workspace={workspaces.find((w) => w.id === hoveredTab.workspaceId) ?? null}
          isInSplit={
            splitView.enabled && getSplitPaneTabIds(splitView).includes(hoveredTab.id)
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
