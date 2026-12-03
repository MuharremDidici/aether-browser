import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  BookOpen,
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
import { useOverlay, useSettings, useTabsCore, useWindowState } from '../store/useBrowserStore';
import {
  getIslandColor,
  getTabIslandKey,
  useTabIslands,
} from '../store/tabIslands';
import { aetherExtras, startWindowDrag } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { getContrastTextColor } from '../utils/theme';
import { TabItem } from './TabItem';

export const Titlebar: React.FC = React.memo(() => {
  const { api, settings } = useSettings();
  const {
    workspaceTabs,
    activeTabId,
    tabGroups,
    activeWorkspace,
    activeWorkspaceId,
    splitView,
  } = useTabsCore();
  const { windowState } = useWindowState();
  const { activePopover, setActivePopover, setTabContextMenu, focusOmnibox, closeAllOverlays } =
    useOverlay();

  const { t } = useI18n();
  const tabStripRef = useRef<HTMLDivElement>(null);
  const activeTabIdRef = useRef(activeTabId);
  activeTabIdRef.current = activeTabId;
  const isHorizontal = settings.tabLayout === 'horizontal';
  const ecoReducedMotion = settings.eco.mode === 'eco' || settings.eco.mode === 'ultra-eco';
  const [dragTabId, setDragTabId] = useState<string | null>(null);
  const [dragOverTabId, setDragOverTabId] = useState<string | null>(null);
  const {
    ungroupedDomains,
    collapsedDomains: collapsedIslands,
    ungroupIslandDomain,
    regroupAllIslands,
    toggleIslandCollapsed,
  } = useTabIslands();

  const workspaceColorHex = activeWorkspace
    ? TAB_GROUP_COLORS[activeWorkspace.color]?.hex ?? '#6366f1'
    : '#6366f1';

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

  const pinnedTabs = useMemo(() => workspaceTabs.filter((tab) => tab.isPinned), [workspaceTabs]);
  const unpinnedTabs = useMemo(() => workspaceTabs.filter((tab) => !tab.isPinned), [workspaceTabs]);

  const handleActivate = useCallback(
    (id: string) => {
      closeAllOverlays(activeTabIdRef.current);
      api.tabs.activate(id);
    },
    [api, closeAllOverlays]
  );

  // Smoothly keep the active tab scrolled into view inside the horizontal strip
  useEffect(() => {
    const strip = tabStripRef.current;
    if (!strip || !activeTabId) return;
    const activeEl = strip.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]');
    activeEl?.scrollIntoView({ behavior: 'smooth', inline: 'nearest', block: 'nearest' });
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

  const renderWorkspaceIcon = (icon: string) => {
    if (icon === 'briefcase') return <Briefcase className="w-3.5 h-3.5" />;
    if (icon === 'shield') return <Shield className="w-3.5 h-3.5" />;
    if (icon === 'book-open') return <BookOpen className="w-3.5 h-3.5" />;
    if (icon === 'layers') return <Layers className="w-3.5 h-3.5" />;
    return <Globe className="w-3.5 h-3.5" />;
  };

  // Group unpinned tabs by manual TabGroup OR Auto Tab Island (consecutive same-domain tabs)
  const renderedHorizontalItems = useMemo(() => {
    if (!isHorizontal) return null;
    const seenGroups = new Set<string>();
    const nodes: React.ReactNode[] = [];

    let i = 0;
    while (i < unpinnedTabs.length) {
      const tab = unpinnedTabs[i];
      if (tab.groupId && groupMap.has(tab.groupId)) {
        const grp = groupMap.get(tab.groupId)!;
        const hex = TAB_GROUP_COLORS[grp.color].hex;
        if (!seenGroups.has(grp.id)) {
          seenGroups.add(grp.id);
          const count = unpinnedTabs.filter((x) => x.groupId === grp.id).length;
          nodes.push(
            <button
              key={`grp-${grp.id}`}
              type="button"
              onClick={() => api.groups.update(grp.id, { collapsed: !grp.collapsed })}
              className="app-no-drag flex items-center gap-1 h-6 px-2 mb-[5px] rounded-md text-[11px] font-semibold shrink-0"
              style={{ backgroundColor: hex, color: getContrastTextColor(hex) }}
              title={`${grp.name} (${count})`}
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
        if (!grp.collapsed) {
          nodes.push(
            <TabItem
              key={tab.id}
              tab={tab}
              isActive={tab.id === activeTabId}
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
        i++;
        continue;
      }

      // Check for Auto Tab Island: 2+ consecutive ungrouped web tabs sharing islandId or hostname
      const ungroupedSet = new Set(ungroupedDomains);
      const islandKey = getTabIslandKey(tab, settings.autoTabIslands, ungroupedSet);

      if (islandKey) {
        let j = i + 1;
        while (j < unpinnedTabs.length) {
          const next = unpinnedTabs[j];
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
              className="relative flex items-end gap-0.5 px-1 rounded-t-xl shrink-0"
              style={{ backgroundColor: `${colorHex}0d` }}
            >
              <span
                aria-hidden="true"
                className="pointer-events-none absolute top-0 left-2 right-2 h-[2px] rounded-full opacity-85"
                style={{ backgroundColor: colorHex }}
              />
              <div
                className="app-no-drag flex items-center gap-0.5 h-6 pl-1.5 pr-1 mb-[4px] rounded-md text-[10px] font-semibold shrink-0 border bg-chrome-surface text-chrome"
                style={{
                  borderColor: `${colorHex}80`,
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
                    onClose={handleClose}
                    onToggleMute={handleToggleMute}
                    onContextMenu={handleContextMenu}
                    onDragStart={setDragTabId}
                    onDragEnterTab={setDragOverTabId}
                    onDropOnTab={handleDropOnTab}
                    onDragEnd={handleDragEnd}
                    isDragOver={dragOverTabId === it.id && dragTabId !== it.id}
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
          tabIndex={tab.id === activeTabId ? 0 : -1}
          isInSplit={
            splitView.enabled &&
            (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
          }
          variant="horizontal"
          reducedMotion={ecoReducedMotion}
          workspaceColorHex={workspaceColorHex}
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
      i++;
    }
    return nodes;
  }, [
    isHorizontal,
    ecoReducedMotion,
    unpinnedTabs,
    groupMap,
    activeTabId,
    splitView,
    api,
    settings.autoTabIslands,
    ungroupedDomains,
    collapsedIslands,
    toggleIslandCollapsed,
    ungroupIslandDomain,
    workspaceColorHex,
    handleActivate,
    handleClose,
    handleToggleMute,
    handleContextMenu,
    dragTabId,
    dragOverTabId,
    handleDropOnTab,
    handleDragEnd,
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
    if (target?.closest('button, input, a, [role="tab"], .app-no-drag')) return;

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

  return (
    <header
      onMouseDown={handleTitlebarMouseDown}
      className="aether-titlebar app-drag flex items-center h-[38px] pl-2 pr-0 bg-chrome-bg border-b border-chrome select-none shrink-0 gap-1.5"
    >
      {/* Workspace / Container Switcher Pill */}
      <button
        type="button"
        aria-label={t('workspace.title')}
        onClick={() =>
          setActivePopover(activePopover === 'workspace' ? 'none' : 'workspace')
        }
        className="app-no-drag flex items-center gap-1.5 h-[26px] px-2 rounded-lg hover:bg-chrome-hover text-[12px] font-medium shrink-0 transition-colors"
      >
        <span
          className="w-2 h-2 rounded-full shrink-0"
          style={{ backgroundColor: workspaceColorHex }}
        />
        <span className="text-chrome-muted">
          {renderWorkspaceIcon(activeWorkspace?.icon ?? 'globe')}
        </span>
        <span className="max-w-[88px] truncate">
          {activeWorkspace?.name ?? t('containers.personal')}
        </span>
        <ChevronDown className="w-3 h-3 text-chrome-muted" />
      </button>

      {/* Private Mode Badge */}
      {activeWorkspace?.isPrivate && (
        <span className="app-no-drag flex items-center gap-1 h-5 px-2 rounded-full bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)] border border-violet-500/40 text-[10px] font-semibold shrink-0">
          <Shield className="w-3 h-3" />
          {t('tabs.privateBadge')}
        </span>
      )}

      {/* Seamless Horizontal Tab Strip (+ button right next to last open tab, sticky on overflow) */}
      {isHorizontal ? (
        <div className="flex items-end flex-1 min-w-0 h-full gap-0.5">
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
              if (!el) return;
              if (Math.abs(e.deltaY) > 0) {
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
            className="flex items-end gap-0.5 min-w-0 flex-1 h-full overflow-x-auto no-scrollbar px-1"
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
                variant="horizontal"
                reducedMotion={ecoReducedMotion}
                workspaceColorHex={workspaceColorHex}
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

            {settings.autoTabIslands && ungroupedDomains.length > 0 && (
              <button
                type="button"
                aria-label={t('islands.regroupAll')}
                title={t('islands.regroupAll')}
                onClick={regroupAllIslands}
                className="app-no-drag btn-ghost h-6 px-1.5 mb-[5px] text-[10px] gap-1 shrink-0"
              >
                <Layers className="w-3 h-3 text-accent" />
                <span className="hidden xl:inline">{t('islands.regroupAll')}</span>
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
              className="app-no-drag sticky right-0 btn-ghost w-7 h-7 mb-[4px] ml-0.5 bg-chrome-bg shrink-0"
            >
              <Plus className="w-3.5 h-3.5" />
            </button>
          </div>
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
          aria-label={t('titlebar.minimize')}
          title={t('titlebar.minimize')}
          onClick={() => api.window.minimize()}
          className="flex items-center justify-center w-11 h-full text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-colors"
        >
          <Minus className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          aria-label={windowState.isMaximized ? t('titlebar.restore') : t('titlebar.maximize')}
          title={windowState.isMaximized ? t('titlebar.restore') : t('titlebar.maximize')}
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
          aria-label={t('common.close')}
          title={t('common.close')}
          onClick={() => api.window.close()}
          className="flex items-center justify-center w-11 h-full text-chrome-muted hover:text-white hover:bg-rose-600 transition-colors"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    </header>
  );
});

Titlebar.displayName = 'Titlebar';
