import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Activity,
  ChevronDown,
  ChevronRight,
  Download,
  Layers,
  Moon,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  Search,
  Settings,
  X,
} from 'lucide-react';
import type { Tab } from '@shared/types';
import { TAB_GROUP_COLORS } from '@shared/constants';
import { useOverlay, useSettings, useTabsCore, useToast } from '../store/useBrowserStore';
import { segmentUnpinnedIntoIslands, useTabIslands } from '../store/tabIslands';
import { aetherExtras, startWindowDrag } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { useTabDrag } from '../hooks/useTabDrag';
import { TabDragGhost, TabHoverCard } from './TabHoverCard';
import { TabItem } from './TabItem';

export const VerticalTabBar: React.FC = React.memo(() => {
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
  } = useOverlay();
  const { showToast } = useToast();

  const { t } = useI18n();
  const listRef = useRef<HTMLDivElement>(null);
  const activeTabIdRef = useRef(activeTabId);
  activeTabIdRef.current = activeTabId;
  const userToggledRef = useRef(false);
  const ecoReducedMotion = settings.eco.mode === 'eco' || settings.eco.mode === 'ultra-eco';
  const [filter, setFilter] = useState('');
  const [hoverInfo, setHoverInfo] = useState<{ tab: Tab; rect: DOMRect } | null>(null);
  const hoverTimerRef = useRef<number | null>(null);
  const lastHoverClosedAtRef = useRef<number>(0);

  const clearHoverTimer = useCallback(() => {
    if (hoverTimerRef.current !== null) {
      window.clearTimeout(hoverTimerRef.current);
      hoverTimerRef.current = null;
    }
  }, []);

  useEffect(() => () => clearHoverTimer(), [clearHoverTimer]);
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

  const { dragState, handleTabPointerDown } = useTabDrag({
    orientation: 'vertical',
    stripRef: listRef,
    totalWindowTabCount: tabs.length,
    onReorder: handleReorder,
    onDetachToWindow: handleDetachToWindow,
    onStartWindowDrag: startWindowDrag,
  });

  useEffect(() => {
    if (dragState || activePopover !== 'none' || tabContextMenu !== null) {
      clearHoverTimer();
      setHoverInfo(null);
    }
  }, [dragState, activePopover, tabContextMenu, clearHoverTimer]);

  const handleHoverStart = useCallback(
    (tab: Tab, rect: DOMRect) => {
      if (dragState || activePopover !== 'none' || tabContextMenu !== null) return;
      clearHoverTimer();
      const recentSwitch = Date.now() - lastHoverClosedAtRef.current < 160;
      if (recentSwitch) {
        setHoverInfo({ tab, rect });
        return;
      }
      hoverTimerRef.current = window.setTimeout(() => {
        hoverTimerRef.current = null;
        setHoverInfo({ tab, rect });
      }, 300);
    },
    [dragState, activePopover, tabContextMenu, clearHoverTimer]
  );

  const handleHoverEnd = useCallback(
    (tabId: string) => {
      clearHoverTimer();
      setHoverInfo((prev) => {
        if (prev && prev.tab.id === tabId) {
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
  const workspaceGroups = useMemo(
    () => tabGroups.filter((g) => g.workspaceId === activeWorkspaceId),
    [tabGroups, activeWorkspaceId]
  );

  const ungroupedTabs = useMemo(
    () =>
      unpinnedTabs.filter(
        (tab) => !tab.groupId || !workspaceGroups.some((g) => g.id === tab.groupId)
      ),
    [unpinnedTabs, workspaceGroups]
  );

  const ungroupedSegments = useMemo(
    () => segmentUnpinnedIntoIslands(ungroupedTabs, settings.autoTabIslands, ungroupedDomains),
    [ungroupedTabs, settings.autoTabIslands, ungroupedDomains]
  );

  const handleActivate = useCallback(
    (id: string) => {
      closeAllOverlays(activeTabIdRef.current);
      api.tabs.activate(id);
    },
    [api, closeAllOverlays]
  );

  useEffect(() => {
    const container = listRef.current;
    if (!container || !activeTabId) return;
    const activeEl = container.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]');
    activeEl?.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
  }, [activeTabId, workspaceTabs.length]);
  const handleClose = useCallback((id: string) => api.tabs.close(id), [api]);
  const handleToggleMute = useCallback((id: string) => api.tabs.toggleMute(id), [api]);
  const handleContextMenu = useCallback(
    (e: React.MouseEvent, tabId: string) => {
      e.preventDefault();
      setTabContextMenu({ tabId, x: e.clientX, y: e.clientY });
    },
    [setTabContextMenu]
  );

  const hibernatedCount = useMemo(
    () => workspaceTabs.filter((tab) => tab.isHibernated).length,
    [workspaceTabs]
  );

  return (
    <aside
      className={`flex flex-col bg-chrome-bg border-r border-chrome shrink-0 select-none ${
        verticalTabsCollapsed ? 'w-14' : 'w-[244px]'
      }`}
    >
      {/* Top Workspace Header + Tab Search + Collapse */}
      <div className="flex items-center gap-1.5 px-2.5 py-2 border-b border-chrome">
        {!verticalTabsCollapsed && (
          <button
            type="button"
            onClick={() => setActivePopover('workspace')}
            className="flex items-center gap-2 flex-1 min-w-0 h-8 px-2.5 rounded-xl bg-chrome-surface border border-chrome hover:border-[var(--aether-border-strong)] text-[12px] font-semibold"
          >
            <span
              className="w-2.5 h-2.5 rounded-full shrink-0"
              style={{
                backgroundColor: activeWorkspace
                  ? TAB_GROUP_COLORS[activeWorkspace.color].hex
                  : '#6366f1',
              }}
            />
            <span className="truncate flex-1 text-left">
              {activeWorkspace?.name ?? t('containers.personal')}
            </span>
            <ChevronDown className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
          </button>
        )}

        {!verticalTabsCollapsed && (
          <button
            type="button"
            aria-label={t('tabs.searchTabs')}
            title={`${t('tabs.searchTabs')} (Ctrl+Shift+A)`}
            onClick={() => setActivePopover('tab-search')}
            className="btn-ghost w-8 h-8 shrink-0"
          >
            <Search className="w-3.5 h-3.5" />
          </button>
        )}

        <button
          type="button"
          aria-label={verticalTabsCollapsed ? t('toolbar.verticalTabs') : t('common.close')}
          aria-expanded={!verticalTabsCollapsed}
          onClick={() => {
            userToggledRef.current = true;
            setVerticalTabsCollapsed(!verticalTabsCollapsed);
          }}
          className="btn-ghost w-8 h-8 shrink-0 mx-auto"
        >
          {verticalTabsCollapsed ? (
            <PanelLeftOpen className="w-4 h-4" />
          ) : (
            <PanelLeftClose className="w-4 h-4" />
          )}
        </button>
      </div>

      {/* Filter Input */}
      {!verticalTabsCollapsed && (
        <div className="px-2.5 pt-2">
          <div className="flex items-center gap-1.5 h-8 px-2.5 rounded-xl bg-chrome-surface border border-chrome focus-within:border-accent">
            <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
            <input
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              placeholder={t('tabs.filterTabs')}
              aria-label={t('tabs.filterTabs')}
              className="w-full bg-transparent text-[12px] outline-none placeholder:text-chrome-muted"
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
        className="flex-1 overflow-y-auto px-2 py-2.5 space-y-1.5"
      >
        {filter.trim() && filteredTabs.length === 0 && (
          <div className="px-2 py-6 text-center text-[11px] text-chrome-muted">
            {t('tabs.noFilterMatches')}
          </div>
        )}
        {pinnedTabs.length > 0 && (
          <div
            className={
              verticalTabsCollapsed
                ? 'space-y-1.5 pb-2 border-b border-chrome'
                : 'grid grid-cols-4 gap-1.5 pb-2.5 mb-1 border-b border-chrome'
            }
          >
            {pinnedTabs.map((tab) => (
              <TabItem
                key={tab.id}
                tab={tab}
                isActive={tab.id === activeTabId}
                tabIndex={tab.id === activeTabId ? 0 : -1}
                isInSplit={
                  splitView.enabled &&
                  (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
                }
                variant="vertical"
                collapsed={verticalTabsCollapsed}
                favoriteTile={!verticalTabsCollapsed}
                reducedMotion={ecoReducedMotion}
                onActivate={handleActivate}
                onClose={handleClose}
                onToggleMute={handleToggleMute}
                onContextMenu={handleContextMenu}
                onPointerDownTab={handleTabPointerDown}
                isDragging={dragState?.tabId === tab.id}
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

        {/* Grouped Tabs */}
        {workspaceGroups.map((group) => {
          const groupTabs = unpinnedTabs.filter((tab) => tab.groupId === group.id);
          if (groupTabs.length === 0) return null;
          const hex = TAB_GROUP_COLORS[group.color].hex;
          return (
            <div key={group.id} className="space-y-1">
              {!verticalTabsCollapsed && (
                <button
                  type="button"
                  onClick={() => api.groups.update(group.id, { collapsed: !group.collapsed })}
                  className="flex items-center gap-1.5 w-full px-2 py-1 rounded-lg text-[11px] font-semibold text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
                >
                  {group.collapsed ? (
                    <ChevronRight className="w-3 h-3" />
                  ) : (
                    <ChevronDown className="w-3 h-3" />
                  )}
                  <span className="w-2 h-2 rounded-full shrink-0" style={{ backgroundColor: hex }} />
                  <span className="truncate flex-1 text-left">{group.name}</span>
                  <span className="text-[10px] tabular-nums">{groupTabs.length}</span>
                </button>
              )}
              {!group.collapsed &&
                groupTabs.map((tab) => (
                  <TabItem
                    key={tab.id}
                    tab={tab}
                    isActive={tab.id === activeTabId}
                    tabIndex={tab.id === activeTabId ? 0 : -1}
                    isInSplit={
                      splitView.enabled &&
                      (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
                    }
                    variant="vertical"
                    collapsed={verticalTabsCollapsed}
                    reducedMotion={ecoReducedMotion}
                    groupColorHex={hex}
                    onActivate={handleActivate}
                    onClose={handleClose}
                    onToggleMute={handleToggleMute}
                    onContextMenu={handleContextMenu}
                    onPointerDownTab={handleTabPointerDown}
                    isDragging={dragState?.tabId === tab.id}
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

        {/* Ungrouped Tabs & Auto Tab Islands */}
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

        {ungroupedSegments.map((seg) => {
          if (seg.type === 'single') {
            const tab = seg.tab;
            return (
              <TabItem
                key={tab.id}
                tab={tab}
                isActive={tab.id === activeTabId}
                tabIndex={tab.id === activeTabId ? 0 : -1}
                isInSplit={
                  splitView.enabled &&
                  (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
                }
                variant="vertical"
                collapsed={verticalTabsCollapsed}
                reducedMotion={ecoReducedMotion}
                onActivate={handleActivate}
                onClose={handleClose}
                onToggleMute={handleToggleMute}
                onContextMenu={handleContextMenu}
                onPointerDownTab={handleTabPointerDown}
                isDragging={dragState?.tabId === tab.id}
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

          const hasActive = seg.tabs.some((x) => x.id === activeTabId);
          const isCollapsed = Boolean(collapsedDomains[seg.key]) && !hasActive;
          const shortLabel = seg.key.split('.')[0] || seg.key;

          return (
            <div
              key={`v-island-${seg.key}-${seg.startIndex}`}
              className="space-y-1 rounded-xl p-1 border"
              style={{
                backgroundColor: `${seg.colorHex}0d`,
                borderColor: `${seg.colorHex}45`,
              }}
            >
              {!verticalTabsCollapsed && (
                <div className="flex items-center gap-1 px-1.5 py-0.5">
                  <button
                    type="button"
                    title={`${isCollapsed ? t('islands.expand') : t('islands.collapse')}: ${seg.key} (${seg.tabs.length})`}
                    onClick={() => toggleIslandCollapsed(seg.key)}
                    className="flex items-center gap-1.5 flex-1 min-w-0 text-left text-[11px] font-semibold text-chrome hover:text-accent"
                  >
                    {isCollapsed ? (
                      <ChevronRight className="w-3 h-3 text-chrome-muted shrink-0" />
                    ) : (
                      <ChevronDown className="w-3 h-3 text-chrome-muted shrink-0" />
                    )}
                    <span
                      className="w-2 h-2 rounded-full shrink-0"
                      style={{ backgroundColor: seg.colorHex }}
                    />
                    <span className="truncate capitalize">{shortLabel}</span>
                    <span className="text-[10px] text-chrome-muted tabular-nums shrink-0">
                      {seg.tabs.length}
                    </span>
                  </button>
                  <button
                    type="button"
                    aria-label={t('islands.ungroup')}
                    title={t('islands.ungroup')}
                    onClick={(e) => {
                      e.stopPropagation();
                      ungroupIslandDomain(seg.key);
                    }}
                    className="p-0.5 rounded text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0"
                  >
                    <X className="w-3 h-3" />
                  </button>
                </div>
              )}

              {(!isCollapsed || verticalTabsCollapsed) &&
                seg.tabs.map((tab) => (
                  <TabItem
                    key={tab.id}
                    tab={tab}
                    isActive={tab.id === activeTabId}
                    tabIndex={tab.id === activeTabId ? 0 : -1}
                    isInSplit={
                      splitView.enabled &&
                      (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
                    }
                    variant="vertical"
                    collapsed={verticalTabsCollapsed}
                    reducedMotion={ecoReducedMotion}
                    islandColorHex={seg.colorHex}
                    onActivate={handleActivate}
                    onClose={handleClose}
                    onToggleMute={handleToggleMute}
                    onContextMenu={handleContextMenu}
                    onPointerDownTab={handleTabPointerDown}
                    isDragging={dragState?.tabId === tab.id}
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

      {/* Clean Bottom Utility Bar (Sleep Idle, Downloads, Performance, Settings) */}
      <div className="px-2 py-2 border-t border-chrome flex items-center justify-between gap-1">
        <button
          type="button"
          onClick={async () => {
            const count = await api.tabs.hibernateInactive();
            showToast(
              count > 0 ? `${count} ${t('tabs.hibernated')}` : t('eco.hibernateNow'),
              'success'
            );
          }}
          aria-label={t('eco.hibernateNow')}
          title={t('eco.hibernateNow')}
          className={`btn-ghost h-8 gap-1.5 text-[11px] ${
            verticalTabsCollapsed ? 'w-9 mx-auto' : 'px-2'
          }`}
        >
          <Moon className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0" />
          {!verticalTabsCollapsed && (
            <span className="truncate">
              {t('tabs.sleepIdle')} {hibernatedCount > 0 ? `(${hibernatedCount})` : ''}
            </span>
          )}
        </button>

        {!verticalTabsCollapsed && (
          <div className="flex items-center gap-0.5 shrink-0">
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

      {hoverInfo && !dragState && (
        <TabHoverCard
          tab={hoverInfo.tab}
          anchorRect={hoverInfo.rect}
          orientation="vertical"
          workspace={workspaces.find((w) => w.id === hoverInfo.tab.workspaceId) ?? null}
          isInSplit={
            splitView.enabled &&
            (splitView.leftTabId === hoverInfo.tab.id ||
              splitView.rightTabId === hoverInfo.tab.id)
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
    </aside>
  );
});

VerticalTabBar.displayName = 'VerticalTabBar';
