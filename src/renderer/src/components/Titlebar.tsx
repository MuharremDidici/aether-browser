import React, { useCallback, useMemo, useRef, useState } from 'react';
import {
  Briefcase,
  ChevronDown,
  ChevronRight,
  Copy,
  Globe,
  Layers,
  Minus,
  Plus,
  Search,
  Shield,
  Square,
  X,
} from 'lucide-react';
import { TAB_GROUP_COLORS } from '@shared/constants';
import { useBrowser } from '../store/useBrowserStore';
import { aetherExtras, startWindowDrag } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { TabItem } from './TabItem';

export const Titlebar: React.FC = () => {
  const {
    api,
    workspaceTabs,
    activeTabId,
    tabGroups,
    activeWorkspace,
    activeWorkspaceId,
    splitView,
    settings,
    windowState,
    activePopover,
    setActivePopover,
    setTabContextMenu,
    focusOmnibox,
  } = useBrowser();

  const { t } = useI18n();
  const tabStripRef = useRef<HTMLDivElement>(null);
  const isHorizontal = settings.tabLayout === 'horizontal';
  const [dragTabId, setDragTabId] = useState<string | null>(null);
  const [dragOverTabId, setDragOverTabId] = useState<string | null>(null);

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

  const groupMap = useMemo(() => {
    const map = new Map<string, (typeof tabGroups)[number]>();
    for (const g of tabGroups) {
      if (g.workspaceId === activeWorkspaceId) map.set(g.id, g);
    }
    return map;
  }, [tabGroups, activeWorkspaceId]);

  const pinnedTabs = useMemo(() => workspaceTabs.filter((t) => t.isPinned), [workspaceTabs]);
  const unpinnedTabs = useMemo(() => workspaceTabs.filter((t) => !t.isPinned), [workspaceTabs]);

  const handleActivate = useCallback((id: string) => api.tabs.activate(id), [api]);
  const handleClose = useCallback((id: string) => api.tabs.close(id), [api]);
  const handleToggleMute = useCallback((id: string) => api.tabs.toggleMute(id), [api]);
  const handleContextMenu = useCallback(
    (e: React.MouseEvent, tabId: string) => {
      e.preventDefault();
      setTabContextMenu({ tabId, x: e.clientX, y: e.clientY });
    },
    [setTabContextMenu]
  );

  const renderWorkspaceIcon = (icon: string) => {
    if (icon === 'briefcase') return <Briefcase className="w-3.5 h-3.5" />;
    if (icon === 'shield') return <Shield className="w-3.5 h-3.5" />;
    if (icon === 'layers') return <Layers className="w-3.5 h-3.5" />;
    return <Globe className="w-3.5 h-3.5" />;
  };

  // Group consecutive unpinned tabs by groupId for clean pill headers in horizontal mode
  const renderedHorizontalItems = useMemo(() => {
    if (!isHorizontal) return null;
    const seenGroups = new Set<string>();
    const nodes: React.ReactNode[] = [];

    for (const tab of unpinnedTabs) {
      if (tab.groupId && groupMap.has(tab.groupId)) {
        const grp = groupMap.get(tab.groupId)!;
        const hex = TAB_GROUP_COLORS[grp.color].hex;
        if (!seenGroups.has(grp.id)) {
          seenGroups.add(grp.id);
          const count = unpinnedTabs.filter((t) => t.groupId === grp.id).length;
          nodes.push(
            <button
              key={`grp-${grp.id}`}
              type="button"
              onClick={() => api.groups.update(grp.id, { collapsed: !grp.collapsed })}
              className="app-no-drag flex items-center gap-1 h-6 px-2 rounded-md text-[11px] font-semibold text-white shrink-0"
              style={{ backgroundColor: hex }}
              title={`${grp.name} (${count} tabs)`}
            >
              {grp.collapsed ? (
                <ChevronRight className="w-3 h-3" />
              ) : (
                <ChevronDown className="w-3 h-3" />
              )}
              <span>{grp.name}</span>
              {grp.collapsed && <span className="opacity-80">({count})</span>}
            </button>
          );
        }
        if (grp.collapsed) continue;
        nodes.push(
          <TabItem
            key={tab.id}
            tab={tab}
            isActive={tab.id === activeTabId}
            isInSplit={
              splitView.enabled &&
              (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
            }
            variant="horizontal"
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
        );
      } else {
        nodes.push(
          <TabItem
            key={tab.id}
            tab={tab}
            isActive={tab.id === activeTabId}
            isInSplit={
              splitView.enabled &&
              (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
            }
            variant="horizontal"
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
        );
      }
    }
    return nodes;
  }, [
    isHorizontal,
    unpinnedTabs,
    groupMap,
    activeTabId,
    splitView,
    api,
    handleActivate,
    handleClose,
    handleToggleMute,
    handleContextMenu,
    dragTabId,
    dragOverTabId,
    handleDropOnTab,
    handleDragEnd,
  ]);

  const handleTitlebarMouseDown = (e: React.MouseEvent<HTMLElement>) => {
    if (e.button !== 0) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest('button, input, a, [role="tab"], .app-no-drag')) return;
    startWindowDrag();
  };

  const handleTitlebarDoubleClick = (e: React.MouseEvent<HTMLElement>) => {
    const target = e.target as HTMLElement | null;
    if (target?.closest('button, input, a, [role="tab"], .app-no-drag')) return;
    api.window.toggleMaximize();
  };

  return (
    <header
      onMouseDown={handleTitlebarMouseDown}
      onDoubleClick={handleTitlebarDoubleClick}
      className="app-drag flex items-center h-[38px] pl-2 pr-0 bg-chrome-bg border-b border-chrome select-none shrink-0 gap-1.5"
    >
      {/* Workspace Switcher Pill */}
      <button
        type="button"
        aria-label="Switch Workspace"
        onClick={() =>
          setActivePopover(activePopover === 'workspace' ? 'none' : 'workspace')
        }
        className="app-no-drag flex items-center gap-1.5 h-[26px] px-2 rounded-lg hover:bg-chrome-hover text-[12px] font-medium shrink-0 transition-colors"
      >
        <span
          className="w-2 h-2 rounded-full shrink-0"
          style={{
            backgroundColor: activeWorkspace
              ? TAB_GROUP_COLORS[activeWorkspace.color].hex
              : '#6366f1',
          }}
        />
        <span className="text-chrome-muted">
          {renderWorkspaceIcon(activeWorkspace?.icon ?? 'globe')}
        </span>
        <span className="max-w-[88px] truncate">{activeWorkspace?.name ?? 'Personal'}</span>
        <ChevronDown className="w-3 h-3 text-chrome-muted" />
      </button>

      {/* Private Mode Badge */}
      {activeWorkspace?.isPrivate && (
        <span className="app-no-drag flex items-center gap-1 h-5 px-2 rounded-full bg-violet-500/20 text-violet-300 border border-violet-500/40 text-[10px] font-semibold shrink-0">
          <Shield className="w-3 h-3" />
          {t('tabs.privateBadge')}
        </span>
      )}

      {/* Seamless Horizontal Tab Strip (wheel-scrollable + pinned '+' button always visible) */}
      {isHorizontal ? (
        <div className="flex items-end flex-1 min-w-0 h-full gap-0.5">
          <div
            ref={tabStripRef}
            role="tablist"
            onWheel={(e) => {
              const el = tabStripRef.current;
              if (!el) return;
              if (Math.abs(e.deltaY) > 0) {
                el.scrollLeft += e.deltaY;
              }
            }}
            className="flex items-end gap-0.5 min-w-0 flex-1 h-full overflow-x-auto no-scrollbar px-1"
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
                variant="horizontal"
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

            {pinnedTabs.length > 0 && unpinnedTabs.length > 0 && (
              <div className="w-px h-4 mb-2 bg-[var(--aether-border)] mx-1 shrink-0" />
            )}

            {renderedHorizontalItems}
          </div>

          <button
            type="button"
            aria-label={t('tabs.newTab')}
            title={`${t('tabs.newTab')} (Ctrl+T)`}
            onClick={async () => {
              await api.tabs.create({ activate: true });
              focusOmnibox();
            }}
            className="app-no-drag btn-ghost w-7 h-7 mb-[4px] shrink-0"
          >
            <Plus className="w-3.5 h-3.5" />
          </button>
        </div>
      ) : (
        <div className="flex items-center gap-2 flex-1 min-w-0 px-2">
          <span className="text-[12px] font-medium tracking-tight text-chrome-muted truncate">
            Aether
          </span>
        </div>
      )}

      {/* Tab Search Trigger (Ctrl+Shift+A) */}
      <button
        type="button"
        aria-label={t('tabs.searchTabs')}
        title={`${t('tabs.searchTabs')} (Ctrl+Shift+A)`}
        onClick={() =>
          setActivePopover(activePopover === 'tab-search' ? 'none' : 'tab-search')
        }
        className={`app-no-drag btn-ghost w-7 h-7 shrink-0 ${
          activePopover === 'tab-search' ? 'bg-accent-soft text-accent' : ''
        }`}
      >
        <Search className="w-3.5 h-3.5" />
      </button>

      {/* Clean Compact Native Windows Controls */}
      <div className="app-no-drag flex items-center h-full shrink-0 ml-1">
        <button
          type="button"
          aria-label="Minimize"
          onClick={() => api.window.minimize()}
          className="flex items-center justify-center w-11 h-full text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-colors"
        >
          <Minus className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          aria-label={windowState.isMaximized ? 'Restore' : 'Maximize'}
          onClick={() => api.window.toggleMaximize()}
          className="flex items-center justify-center w-11 h-full text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-colors"
        >
          {windowState.isMaximized ? (
            <Copy className="w-3 h-3" />
          ) : (
            <Square className="w-3 h-3" />
          )}
        </button>
        <button
          type="button"
          aria-label="Close"
          onClick={() => api.window.close()}
          className="flex items-center justify-center w-11 h-full text-chrome-muted hover:text-white hover:bg-rose-600 transition-colors"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    </header>
  );
};
