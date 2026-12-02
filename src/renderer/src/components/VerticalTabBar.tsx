import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Activity,
  ChevronDown,
  ChevronRight,
  Download,
  Moon,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  Search,
  Settings,
} from 'lucide-react';
import { TAB_GROUP_COLORS } from '@shared/constants';
import { useOverlay, useSettings, useTabs, useToast } from '../store/useBrowserStore';
import { aetherExtras } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { TabItem } from './TabItem';

export const VerticalTabBar: React.FC = () => {
  const { api, settings } = useSettings();
  const {
    workspaceTabs,
    activeTabId,
    tabGroups,
    activeWorkspace,
    activeWorkspaceId,
    splitView,
    openInternalPage,
  } = useTabs();
  const {
    verticalTabsCollapsed,
    setVerticalTabsCollapsed,
    setActivePopover,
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
  const [dragTabId, setDragTabId] = useState<string | null>(null);
  const [dragOverTabId, setDragOverTabId] = useState<string | null>(null);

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

  const handleDropOnTab = useCallback(
    async (targetId: string) => {
      if (dragTabId && dragTabId !== targetId) {
        await aetherExtras.reorderTabs(dragTabId, targetId);
      }
      setDragTabId(null);
      setDragOverTabId(null);
    },
    [dragTabId]
  );

  const handleDragEnd = useCallback(() => {
    setDragTabId(null);
    setDragOverTabId(null);
  }, []);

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
              {activeWorkspace?.name ?? 'Personal'}
            </span>
            <ChevronDown className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
          </button>
        )}

        {!verticalTabsCollapsed && (
          <button
            type="button"
            title={`${t('tabs.searchTabs')} (Ctrl+Shift+A)`}
            onClick={() => setActivePopover('tab-search')}
            className="btn-ghost w-8 h-8 shrink-0"
          >
            <Search className="w-3.5 h-3.5" />
          </button>
        )}

        <button
          type="button"
          aria-label={verticalTabsCollapsed ? 'Expand sidebar' : 'Collapse sidebar'}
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
          <div className="flex items-center gap-1.5 h-8 px-2.5 rounded-xl bg-chrome-surface border border-chrome">
            <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
            <input
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              placeholder={t('tabs.filterTabs')}
              className="w-full bg-transparent text-[12px] outline-none placeholder:text-chrome-muted"
            />
          </div>
        </div>
      )}

      {/* Scrollable Tabs & Arc-Style Pinned Favorites Grid */}
      <div ref={listRef} className="flex-1 overflow-y-auto px-2 py-2.5 space-y-1.5">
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
                onDragStart={setDragTabId}
                onDragEnterTab={setDragOverTabId}
                onDropOnTab={handleDropOnTab}
                onDragEnd={handleDragEnd}
                isDragOver={dragOverTabId === tab.id && dragTabId !== tab.id}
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
                    onDragStart={setDragTabId}
                    onDragEnterTab={setDragOverTabId}
                    onDropOnTab={handleDropOnTab}
                    onDragEnd={handleDragEnd}
                    isDragOver={dragOverTabId === tab.id && dragTabId !== tab.id}
                  />
                ))}
            </div>
          );
        })}

        {/* Ungrouped Tabs */}
        {unpinnedTabs
          .filter((tab) => !tab.groupId || !workspaceGroups.some((g) => g.id === tab.groupId))
          .map((tab) => (
            <TabItem
              key={tab.id}
              tab={tab}
              isActive={tab.id === activeTabId}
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
              onDragStart={setDragTabId}
              onDragEnterTab={setDragOverTabId}
              onDropOnTab={handleDropOnTab}
              onDragEnd={handleDragEnd}
              isDragOver={dragOverTabId === tab.id && dragTabId !== tab.id}
            />
          ))}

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
          title={t('eco.hibernateNow')}
          className={`btn-ghost h-8 gap-1.5 text-[11px] ${
            verticalTabsCollapsed ? 'w-9 mx-auto' : 'px-2'
          }`}
        >
          <Moon className="w-3.5 h-3.5 text-amber-400 shrink-0" />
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
              title={t('menu.downloads')}
              onClick={() => openInternalPage('downloads')}
              className="btn-ghost w-7 h-7"
            >
              <Download className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              title={t('menu.performance')}
              onClick={() => openInternalPage('performance')}
              className="btn-ghost w-7 h-7"
            >
              <Activity className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              title={t('menu.settings')}
              onClick={() => openInternalPage('settings')}
              className="btn-ghost w-7 h-7"
            >
              <Settings className="w-3.5 h-3.5" />
            </button>
          </div>
        )}
      </div>
    </aside>
  );
};
