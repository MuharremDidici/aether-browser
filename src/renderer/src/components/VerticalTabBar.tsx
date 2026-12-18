import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Archive,
  ArrowLeft,
  ArrowRight,
  ChevronDown,
  ChevronRight,
  Folder,
  FolderPlus,
  Globe,
  Headphones,
  Layers,
  Lock,
  Moon,
  PanelLeftClose,
  PanelLeftDashed,
  PanelLeftOpen,
  Pause,
  Play,
  Plus,
  RotateCcw,
  RotateCw,
  Rss,
  Search,
  Settings,
  Shield,
  SplitSquareHorizontal,
  Volume2,
  VolumeX,
  X,
} from 'lucide-react';
import type { ClosedTabEntry, Tab, TabFolder, TabGroup } from '@shared/types';
import {
  useApi,
  useCapabilities,
  useOmniboxOverlay,
  useOverlayCore,
  useSettingsCore,
  useShieldStats,
  useTabsCore,
  useToast,
} from '../store/useBrowserStore';
import {
  buildTabFolderTree,
  getEssentialsTabs,
  getTabsInFolder,
  getVisibleTabStripTabs,
  getWorkspacePinnedTabs,
  segmentUnpinnedIntoIslands,
  useTabIslands,
  type TabFolderTreeNode,
} from '../store/tabIslands';
import { startWindowDrag } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { getTabDragTransformStyle, useTabDrag } from '../hooks/useTabDrag';
import { useWindowDragHandle } from '../hooks/useWindowDragHandle';
import {
  getGroupColorHex,
  normalizeHexColor,
  shouldReduceMotionForEco,
} from '../utils/theme';
import { getHostname } from '../utils/format';
import { isSplitViewShowingForTab } from '../utils/splitView';
import { SiteFavicon } from './chrome/SiteFavicon';
import { PrivateModeBadge } from './chrome/PrivateModeBadge';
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

const VERTICAL_WIDTH_KEY = 'aether.verticalTabsWidth';
const DEFAULT_VERTICAL_WIDTH = 244;
const MIN_VERTICAL_WIDTH = 180;
const MAX_VERTICAL_WIDTH = 380;
const VERTICAL_ROW_CONTAINMENT: React.CSSProperties = {
  contentVisibility: 'auto',
  containIntrinsicSize: 'auto 36px',
};

function loadSavedVerticalWidth(): number {
  try {
    const raw = localStorage.getItem(VERTICAL_WIDTH_KEY);
    if (!raw) return DEFAULT_VERTICAL_WIDTH;
    const n = Number(raw);
    if (Number.isFinite(n)) {
      return Math.max(MIN_VERTICAL_WIDTH, Math.min(MAX_VERTICAL_WIDTH, Math.round(n)));
    }
  } catch {
    // ignore storage errors
  }
  return DEFAULT_VERTICAL_WIDTH;
}

const VerticalRailShieldStrip: React.FC = React.memo(() => {
  const { shieldStats } = useShieldStats();
  const { t } = useI18n();
  const totalBlocked = shieldStats?.totalBlocked ?? 0;
  return (
    <div className="mx-2 mb-1.5 px-2.5 py-1.5 rounded-lg bg-[var(--aether-tonal-surface)] flex items-center justify-between gap-2 text-[11px] shrink-0">
      <div className="flex items-center gap-1.5 min-w-0">
        <Shield className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
        <span className="truncate font-medium text-chrome">{t('shell.shieldActive')}</span>
      </div>
      <span className="font-mono text-[11px] tabular-nums text-[var(--aether-tonal-teal)] shrink-0">
        {t('shell.blockedCount', { count: String(totalBlocked) })}
      </span>
    </div>
  );
});
VerticalRailShieldStrip.displayName = 'VerticalRailShieldStrip';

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
  const { showToast } = useToast();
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
  const [widthPx, setWidthPx] = useState<number>(() => loadSavedVerticalWidth());
  const [isResizing, setIsResizing] = useState(false);

  useEffect(() => {
    if (typeof window === 'undefined') return;
    window.dispatchEvent(new CustomEvent('aether:sync-insets'));
  }, [widthPx, verticalTabsCollapsed]);
  const resizeCleanupRef = useRef<(() => void) | null>(null);
  const [hoverInfo, setHoverInfo] = useState<{ tabId: string; rect: DOMRect } | null>(null);
  const [groupContextMenu, setGroupContextMenu] = useState<GroupContextMenuState | null>(null);
  const [externalDropPreview, setExternalDropPreview] = useState<{
    active: boolean;
    ratio?: number;
  }>({ active: false });
  const [archivedDrawerOpen, setArchivedDrawerOpen] = useState(false);
  const [archivedEntries, setArchivedEntries] = useState<ClosedTabEntry[]>([]);
  const [creatingFolderKind, setCreatingFolderKind] = useState<'folder' | 'live' | null>(null);
  const [newFolderName, setNewFolderName] = useState('');
  const [newLiveFeedUrl, setNewLiveFeedUrl] = useState('');
  const hoverTimerRef = useRef<number | null>(null);
  const lastHoverClosedAtRef = useRef<number>(0);
  const lastWheelWorkspaceSwitchRef = useRef<number>(0);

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

  useEffect(
    () => () => {
      clearHoverTimer();
      resizeCleanupRef.current?.();
    },
    [clearHoverTimer]
  );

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
  }, [dragState, activePopover, tabContextMenu, groupContextMenu, omniboxDropdownOpen, clearHoverTimer]);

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
    [lastDragEndedAtRef, clearHoverTimer]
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

  const lockedIdSet = useMemo(
    () => new Set(lockedWorkspaceIds ?? []),
    [lockedWorkspaceIds]
  );
  const effectiveScope =
    settings.tabStripScope === 'unified' || tabStripScope === 'unified'
      ? 'unified'
      : 'workspace';
  const isUnifiedStrip = Boolean(
    effectiveScope === 'unified' &&
      activeWorkspace &&
      !activeWorkspace.isPrivate &&
      !activeWorkspace.strictIsolation &&
      !activeWorkspace.lockedByBiometric &&
      !lockedIdSet.has(activeWorkspace.id)
  );
  const baseStripTabs = useMemo(
    () =>
      isUnifiedStrip
        ? getVisibleTabStripTabs(tabs, workspaces, activeWorkspaceId, 'unified', lockedIdSet)
        : workspaceTabs,
    [isUnifiedStrip, tabs, workspaces, activeWorkspaceId, lockedIdSet, workspaceTabs]
  );

  useEffect(() => {
    const validIds = new Set(baseStripTabs.map((tab) => tab.id));
    pruneTabSelection(validIds);
  }, [baseStripTabs]);
  const workspaceColorById = useMemo(() => {
    const map = new Map<string, string>();
    for (const ws of workspaces) {
      map.set(ws.id, normalizeHexColor(ws.accentOverride) ?? getGroupColorHex(ws.color));
    }
    return map;
  }, [workspaces]);

  const filteredTabs = useMemo(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return baseStripTabs;
    return baseStripTabs.filter(
      (tab) => tab.title.toLowerCase().includes(q) || tab.url.toLowerCase().includes(q)
    );
  }, [baseStripTabs, filter]);

  const essentialsTabs = useMemo(() => {
    const raw = getEssentialsTabs(tabs, workspaces, lockedIdSet);
    const q = filter.trim().toLowerCase();
    if (!q) return raw;
    return raw.filter(
      (tab) => tab.title.toLowerCase().includes(q) || tab.url.toLowerCase().includes(q)
    );
  }, [tabs, workspaces, lockedIdSet, filter]);

  const pinnedTabs = useMemo(() => {
    const essentialIds = new Set(essentialsTabs.map((t) => t.id));
    if (isUnifiedStrip) {
      return filteredTabs.filter(
        (tab) => !essentialIds.has(tab.id) && (tab.pinTier === 'workspace' || tab.isPinned)
      );
    }
    return getWorkspacePinnedTabs(filteredTabs, activeWorkspaceId).filter(
      (tab) => !essentialIds.has(tab.id)
    );
  }, [filteredTabs, essentialsTabs, isUnifiedStrip, activeWorkspaceId]);

  const workspaceFolders = useMemo(
    () => (tabFolders ?? []).filter((f) => f.workspaceId === activeWorkspaceId),
    [tabFolders, activeWorkspaceId]
  );
  const folderIdSet = useMemo(
    () => new Set(workspaceFolders.map((f) => f.id)),
    [workspaceFolders]
  );
  const folderTree = useMemo(
    () => buildTabFolderTree(tabFolders ?? [], activeWorkspaceId),
    [tabFolders, activeWorkspaceId]
  );

  const unpinnedTabs = useMemo(
    () =>
      filteredTabs.filter(
        (tab) =>
          tab.pinTier !== 'essential' &&
          !tab.isPinned &&
          tab.pinTier !== 'workspace' &&
          (!tab.folderId || !folderIdSet.has(tab.folderId))
      ),
    [filteredTabs, folderIdSet]
  );
  const pinnedIds = useMemo(
    () => [...essentialsTabs.map((tab) => tab.id), ...pinnedTabs.map((tab) => tab.id)],
    [essentialsTabs, pinnedTabs]
  );
  const workspaceGroups = useMemo(
    () => tabGroups.filter((g) => g.workspaceId === activeWorkspaceId),
    [tabGroups, activeWorkspaceId]
  );
  const groupMap = useMemo(() => {
    const map = new Map<string, TabGroup>();
    for (const g of workspaceGroups) map.set(g.id, g);
    return map;
  }, [workspaceGroups]);

  type VerticalUnpinnedEntry =
    | {
        kind: 'group';
        key: string;
        group: TabGroup;
        tabs: Tab[];
        totalCount: number;
        collapsed: boolean;
      }
    | { kind: 'single'; key: string; tab: Tab }
    | { kind: 'island'; key: string; islandKey: string; colorHex: string; tabs: Tab[] };

  // Build render entries in exact unpinnedTabs order so ungrouped tabs dragged above groups never snap back
  const verticalUnpinnedEntries = useMemo<VerticalUnpinnedEntry[]>(() => {
    const entries: VerticalUnpinnedEntry[] = [];
    const groupCounts = new Map<string, number>();
    for (const tab of unpinnedTabs) {
      if (tab.groupId && groupMap.has(tab.groupId)) {
        groupCounts.set(tab.groupId, (groupCounts.get(tab.groupId) ?? 0) + 1);
      }
    }
    const seenCollapsedGroups = new Set<string>();
    const hasFilter = Boolean(filter.trim());

    let i = 0;
    while (i < unpinnedTabs.length) {
      const tab = unpinnedTabs[i];
      if (!tab) break;
      if (tab.groupId && groupMap.has(tab.groupId)) {
        const grp = groupMap.get(tab.groupId)!;
        let j = i + 1;
        while (j < unpinnedTabs.length && unpinnedTabs[j]?.groupId === grp.id) {
          j++;
        }
        const segmentTabs = unpinnedTabs.slice(i, j);
        const totalCount = groupCounts.get(grp.id) ?? segmentTabs.length;
        const isGroupCollapsed = grp.collapsed && !hasFilter;
        if (isGroupCollapsed) {
          if (!seenCollapsedGroups.has(grp.id)) {
            seenCollapsedGroups.add(grp.id);
            entries.push({
              kind: 'group',
              key: `v-grp-${grp.id}-${i}`,
              group: grp,
              tabs: segmentTabs,
              totalCount,
              collapsed: true,
            });
          }
        } else {
          entries.push({
            kind: 'group',
            key: `v-grp-${grp.id}-${i}`,
            group: grp,
            tabs: segmentTabs,
            totalCount,
            collapsed: false,
          });
        }
        i = j;
        continue;
      }

      let j = i + 1;
      while (j < unpinnedTabs.length) {
        const next = unpinnedTabs[j];
        if (!next || (next.groupId && groupMap.has(next.groupId))) break;
        j++;
      }
      const ungroupedRun = unpinnedTabs.slice(i, j);
      const segments = segmentUnpinnedIntoIslands(
        ungroupedRun,
        settings.autoTabIslands,
        ungroupedDomains
      );
      for (const seg of segments) {
        if (seg.type === 'single') {
          entries.push({ kind: 'single', key: seg.tab.id, tab: seg.tab });
        } else {
          entries.push({
            kind: 'island',
            key: `v-island-${seg.key}-${i}-${seg.startIndex}`,
            islandKey: seg.key,
            colorHex: seg.colorHex,
            tabs: seg.tabs,
          });
        }
      }
      i = j;
    }
    return entries;
  }, [unpinnedTabs, groupMap, filter, settings.autoTabIslands, ungroupedDomains]);

  // Exact DOM-ordered visible unpinned tab IDs for useTabDrag & shift-selection
  const visibleUnpinnedIds = useMemo(() => {
    const ids: string[] = [];
    for (const entry of verticalUnpinnedEntries) {
      if (entry.kind === 'group') {
        if (!entry.collapsed) {
          for (const tab of entry.tabs) ids.push(tab.id);
        }
      } else if (entry.kind === 'single') {
        ids.push(entry.tab.id);
      } else {
        const hasActive = entry.tabs.some((x) => x.id === activeTabId);
        const isCollapsed = Boolean(collapsedDomains[entry.islandKey]) && !hasActive;
        if (!isCollapsed || verticalTabsCollapsed) {
          for (const tab of entry.tabs) ids.push(tab.id);
        }
      }
    }
    return ids;
  }, [verticalUnpinnedEntries, activeTabId, collapsedDomains, verticalTabsCollapsed]);

  const allVisibleTabIds = useMemo(
    () => [...pinnedIds, ...visibleUnpinnedIds],
    [pinnedIds, visibleUnpinnedIds]
  );
  const focusableTabId = useMemo(
    () =>
      activeTabId && allVisibleTabIds.includes(activeTabId)
        ? activeTabId
        : (allVisibleTabIds[0] ?? null),
    [activeTabId, allVisibleTabIds]
  );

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
      if (e.shiftKey) {
        selectTabRange(allVisibleTabIds, tab.id, activeTabIdRef.current);
      } else if (e.ctrlKey || e.metaKey) {
        toggleTabSelection(tab.id, activeTabIdRef.current);
      }
    },
    [allVisibleTabIds]
  );

  useEffect(() => {
    const container = listRef.current;
    if (!container || !activeTabId) return;
    const activeEl = container.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]');
    activeEl?.scrollIntoView({
      behavior: ecoReducedMotion ? 'auto' : 'smooth',
      block: 'nearest',
    });
  }, [activeTabId, workspaceTabs.length, ecoReducedMotion]);

  useEffect(() => {
    const container = listRef.current;
    if (!container) return;
    const onScroll = () => {
      clearHoverTimer();
      setHoverInfo(null);
    };
    container.addEventListener('scroll', onScroll, { passive: true });
    return () => container.removeEventListener('scroll', onScroll);
  }, [clearHoverTimer]);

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

  const hibernatedCount = useMemo(
    () => workspaceTabs.filter((tab) => tab.isHibernated).length,
    [workspaceTabs]
  );

  const nowPlayingTab = useMemo(
    () =>
      workspaceTabs.find((tab) => tab.isAudible) ??
      tabs.find((tab) => tab.isAudible) ??
      workspaceTabs.find((tab) => tab.mediaPaused || tab.isMuted) ??
      tabs.find((tab) => tab.mediaPaused || tab.isMuted) ??
      null,
    [tabs, workspaceTabs]
  );

  const framedCanvas = settings.framedCanvas ?? true;
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const isNarrowWidth = widthPx < 220;

  const handleResizePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || verticalTabsCollapsed) return;
    e.preventDefault();
    resizeCleanupRef.current?.();
    const startX = e.clientX;
    const startWidth = widthPx;
    const targetEl = e.currentTarget;
    const pointerId = e.pointerId;
    setIsResizing(true);
    try {
      targetEl.setPointerCapture(pointerId);
    } catch {
      // ignore synthetic events
    }

    let latestWidth = startWidth;
    let pendingWidth = startWidth;
    let rafId: number | null = null;
    const onMove = (ev: PointerEvent) => {
      const next = Math.max(
        MIN_VERTICAL_WIDTH,
        Math.min(MAX_VERTICAL_WIDTH, Math.round(startWidth + (ev.clientX - startX)))
      );
      latestWidth = next;
      pendingWidth = next;
      if (rafId === null) {
        rafId = window.requestAnimationFrame(() => {
          rafId = null;
          setWidthPx(pendingWidth);
        });
      }
    };
    const cleanup = () => {
      if (rafId !== null) {
        window.cancelAnimationFrame(rafId);
        rafId = null;
      }
      setIsResizing(false);
      window.removeEventListener('pointermove', onMove, true);
      window.removeEventListener('pointerup', onUp, true);
      window.removeEventListener('pointercancel', onUp, true);
      window.removeEventListener('blur', onUp);
      try {
        if (targetEl.hasPointerCapture?.(pointerId)) {
          targetEl.releasePointerCapture(pointerId);
        }
      } catch {
        // ignore
      }
      if (resizeCleanupRef.current === cleanup) {
        resizeCleanupRef.current = null;
      }
    };
    const onUp = () => {
      cleanup();
      setWidthPx(latestWidth);
      try {
        localStorage.setItem(VERTICAL_WIDTH_KEY, String(latestWidth));
      } catch {
        // ignore
      }
      window.dispatchEvent(new CustomEvent('aether:sync-insets'));
      invalidateCutouts?.();
    };
    resizeCleanupRef.current = cleanup;
    window.addEventListener('pointermove', onMove, true);
    window.addEventListener('pointerup', onUp, true);
    window.addEventListener('pointercancel', onUp, true);
    window.addEventListener('blur', onUp);
  };

  const cycleWorkspaceByWheel = useCallback(
    (e: React.WheelEvent<HTMLElement>) => {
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
    },
    [workspaces, activeWorkspaceId, api]
  );

  const handleToggleArchivedDrawer = useCallback(async () => {
    const nextOpen = !archivedDrawerOpen;
    setArchivedDrawerOpen(nextOpen);
    if (nextOpen) {
      try {
        const closed = await api.tabs.getClosed();
        setArchivedEntries(
          closed.filter((entry) => entry.workspaceId === activeWorkspaceId)
        );
      } catch {
        setArchivedEntries([]);
      }
    }
  }, [archivedDrawerOpen, api, activeWorkspaceId]);

  const handleArchiveToday = useCallback(async () => {
    try {
      const count = (await api.tabs.archiveToday?.(settings.todayAutoArchiveHours ?? 24)) ?? 0;
      showToast(t('spaces.archivedToast', { count }), count > 0 ? 'success' : 'info');
      if (archivedDrawerOpen) {
        const closed = await api.tabs.getClosed();
        setArchivedEntries(closed.filter((entry) => entry.workspaceId === activeWorkspaceId));
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  }, [api, settings.todayAutoArchiveHours, showToast, t, archivedDrawerOpen, activeWorkspaceId]);

  const handleCreateFolder = useCallback(
    async (e: React.FormEvent) => {
      e.preventDefault();
      const name = newFolderName.trim();
      if (!name) return;
      const isLive = creatingFolderKind === 'live';
      const feedUrl = newLiveFeedUrl.trim();
      if (isLive && !/^https:\/\//i.test(feedUrl)) {
        showToast(t('spaces.liveFeedInvalid'), 'error');
        return;
      }
      const folder: TabFolder = {
        id: `fld-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
        name,
        workspaceId: activeWorkspaceId,
        parentFolderId: null,
        color: activeWorkspace?.color ?? 'indigo',
        collapsed: false,
        order: workspaceFolders.length,
        liveConfig: isLive
          ? {
              sourceType: 'rss',
              feedUrl,
              pollIntervalSecs: 300,
              lastPolledAt: 0,
              maxItems: 10,
              enabled: true,
            }
          : null,
      };
      try {
        await api.folders?.upsert(folder);
        setNewFolderName('');
        setNewLiveFeedUrl('');
        setCreatingFolderKind(null);
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [
      newFolderName,
      creatingFolderKind,
      newLiveFeedUrl,
      activeWorkspaceId,
      activeWorkspace?.color,
      workspaceFolders.length,
      api,
      showToast,
      t,
    ]
  );

  const hoveredTab = hoverInfo ? tabs.find((tab) => tab.id === hoverInfo.tabId) ?? null : null;
  const isClassicVertical =
    (settings.chromeStyle ?? 'island') === 'classic' && settings.tabLayout === 'vertical';
  const handleHeaderMouseDown = useWindowDragHandle({
    onToggleMaximize: () => api.window.toggleMaximize(),
    tabId: activeTabId ?? undefined,
    disabled: isClassicVertical,
  });

  return (
    <aside
      style={!verticalTabsCollapsed ? { width: `${widthPx}px` } : undefined}
      className={`relative flex flex-col shrink-0 select-none ${
        framedCanvas
          ? `rounded-[12px] border border-chrome ${ecoReducedMotion ? 'bg-chrome-bg surface-specular' : 'aether-glass'}`
          : `${ecoReducedMotion ? 'bg-chrome-bg' : 'aether-glass'} border-t border-r border-chrome`
      } ${verticalTabsCollapsed ? 'w-14' : ''}`}
    >
      {/* Top Draggable Navigation & Utility Row (36px) */}
      <div
        onMouseDown={isClassicVertical ? undefined : handleHeaderMouseDown}
        className={`flex items-center gap-1 h-[36px] border-b border-chrome shrink-0 ${
          isClassicVertical && !verticalTabsCollapsed ? 'justify-end' : 'justify-between'
        } ${isNarrowWidth && !verticalTabsCollapsed ? 'px-2' : 'px-2.5'}`}
      >
        {!verticalTabsCollapsed && !isClassicVertical && (
          <div className="flex items-center gap-0.5 shrink-0">
            <button
              type="button"
              disabled={!activeTab?.canGoBack}
              onClick={() => {
                if (activeTabId) void api.tabs.goBack(activeTabId);
              }}
              aria-label={t('toolbar.back')}
              title={t('toolbar.back')}
              className="btn-ghost w-7 h-7 disabled:opacity-35"
            >
              <ArrowLeft className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              disabled={!activeTab?.canGoForward}
              onClick={() => {
                if (activeTabId) void api.tabs.goForward(activeTabId);
              }}
              aria-label={t('toolbar.forward')}
              title={t('toolbar.forward')}
              className="btn-ghost w-7 h-7 disabled:opacity-35"
            >
              <ArrowRight className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={(e) => {
                if (!activeTabId) return;
                if (activeTab?.isLoading) void api.tabs.stop(activeTabId);
                else void api.tabs.reload(activeTabId, e.shiftKey || e.ctrlKey || e.metaKey);
              }}
              aria-label={activeTab?.isLoading ? t('toolbar.stop') : t('toolbar.reload')}
              title={activeTab?.isLoading ? t('toolbar.stop') : t('toolbar.reload')}
              className="btn-ghost w-7 h-7"
            >
              {activeTab?.isLoading ? (
                <X className="w-3.5 h-3.5" />
              ) : (
                <RotateCw className="w-3.5 h-3.5" />
              )}
            </button>
          </div>
        )}

        <div
          className={`flex items-center gap-0.5 ${
            verticalTabsCollapsed ? 'w-full flex-col justify-center gap-1' : 'shrink-0'
          }`}
        >
          {!verticalTabsCollapsed && (
            <button
              type="button"
              data-tab-search-trigger="true"
              aria-label={t('tabs.filterTabs')}
              aria-expanded={filterOpen || filter.trim().length > 0}
              title={`${t('tabs.filterTabs')} (Ctrl+Shift+A)`}
              onClick={() => {
                if (filterOpen || filter.trim()) {
                  setFilter('');
                  setFilterOpen(false);
                } else {
                  setFilterOpen(true);
                  window.requestAnimationFrame(() => filterInputRef.current?.focus());
                }
              }}
              className={`btn-ghost w-7 h-7 shrink-0 ${
                filterOpen || filter.trim() ? 'bg-accent-soft text-accent' : ''
              }`}
            >
              <Search className="w-3.5 h-3.5" />
            </button>
          )}
          <button
            type="button"
            title={verticalTabsCollapsed ? t('tabs.expandVertical') : t('tabs.collapseVertical')}
            aria-label={
              verticalTabsCollapsed ? t('tabs.expandVertical') : t('tabs.collapseVertical')
            }
            aria-expanded={!verticalTabsCollapsed}
            onClick={() => {
              userToggledRef.current = true;
              setVerticalTabsCollapsed(!verticalTabsCollapsed);
            }}
            className="btn-ghost w-7 h-7 shrink-0"
          >
            {verticalTabsCollapsed ? (
              <PanelLeftOpen className="w-4 h-4" />
            ) : (
              <PanelLeftClose className="w-4 h-4" />
            )}
          </button>
          {!verticalTabsCollapsed && (
            <button
              type="button"
              aria-label={t('compact.autoHideSidebar')}
              aria-pressed={Boolean(settings.sidebarAutoHide)}
              title={t('compact.autoHideSidebarDesc')}
              onClick={() =>
                void api.settings.update({ sidebarAutoHide: !settings.sidebarAutoHide })
              }
              className={`btn-ghost w-7 h-7 shrink-0 ${
                settings.sidebarAutoHide ? 'bg-accent-soft text-accent' : ''
              }`}
            >
              <PanelLeftDashed className="w-3.5 h-3.5" />
            </button>
          )}
          {verticalTabsCollapsed && (
            <button
              type="button"
              data-tab-search-trigger="true"
              aria-label={t('tabs.searchTabs')}
              aria-expanded={activePopover === 'tab-search'}
              title={`${t('tabs.searchTabs')} (Ctrl+Shift+A)`}
              onClick={() =>
                setActivePopover(activePopover === 'tab-search' ? 'none' : 'tab-search')
              }
              className={`btn-ghost w-7 h-7 shrink-0 ${
                activePopover === 'tab-search' ? 'bg-accent-soft text-accent' : ''
              }`}
            >
              <Search className="w-3.5 h-3.5" />
            </button>
          )}
          {verticalTabsCollapsed && isPrivateMode && (
            <PrivateModeBadge variant="compact" align="start" />
          )}
        </div>
      </div>

      {/* Single Crisp Workspace Header & On-Demand Filter */}
      {!verticalTabsCollapsed && (
        <div className={`${isNarrowWidth ? 'px-2' : 'px-2.5'} pt-2 space-y-1.5 relative z-30`}>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              aria-label={t('workspace.title')}
              title={t('workspace.title')}
              aria-expanded={activePopover === 'workspace'}
              data-popover-trigger="workspace"
              onWheel={cycleWorkspaceByWheel}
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
              <span className="truncate flex-1 text-left">
                {getLocalizedWorkspaceName(activeWorkspace, t)}
              </span>
              <ChevronDown className="w-3 h-3 text-chrome-muted shrink-0" />
            </button>
            {isPrivateMode && <PrivateModeBadge align="start" />}
          </div>
          {!isNarrowWidth && workspaces.length > 1 && (
            <div
              role="group"
              aria-label={t('workspace.title')}
              data-space-rail="true"
              onWheel={cycleWorkspaceByWheel}
              className="flex items-center gap-1 p-1 rounded-lg bg-[var(--aether-tonal-surface)] overflow-x-auto no-scrollbar"
            >
              {workspaces.map((ws) => {
                const isSelectedWs = ws.id === activeWorkspaceId;
                const wsColor =
                  normalizeHexColor(ws.accentOverride) ?? getGroupColorHex(ws.color);
                const wsLabel = getLocalizedWorkspaceName(ws, t);
                return (
                  <button
                    key={ws.id}
                    type="button"
                    aria-label={wsLabel}
                    aria-pressed={isSelectedWs}
                    onClick={() => {
                      if (!isSelectedWs) void api.workspaces.switch(ws.id);
                    }}
                    title={wsLabel}
                    className={`relative flex items-center justify-center gap-1 min-w-[28px] h-6 px-1.5 rounded-md text-[11px] font-semibold shrink-0 transition-[background-color,color] ${
                      isSelectedWs
                        ? 'bg-[var(--aether-tonal-surface-lowest)] text-chrome shadow-sm'
                        : 'text-chrome-muted hover:text-chrome'
                    }`}
                  >
                    <span
                      className="w-1.5 h-1.5 rounded-full shrink-0"
                      style={{ backgroundColor: wsColor }}
                    />
                    {renderWorkspaceIcon(ws.icon, 'w-3 h-3 shrink-0')}
                    {ws.lockedByBiometric && <Lock className="w-2.5 h-2.5 shrink-0" />}
                  </button>
                );
              })}
            </div>
          )}
          {(filterOpen || filter.trim().length > 0) && (
            <div className="flex items-center gap-1.5 h-7 px-2.5 rounded-lg bg-chrome-input/80 border border-chrome focus-within:border-accent focus-within:bg-chrome-surface focus-within:shadow-[0_0_0_2px_var(--aether-accent-ring)] transition-[border-color,background-color,box-shadow]">
              <Search className="w-3 h-3 text-chrome-muted shrink-0" />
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
                className="w-full bg-transparent text-[11.5px] text-chrome outline-none placeholder:text-chrome-muted"
              />
              <button
                type="button"
                aria-label={t('common.clear')}
                title={t('common.clear')}
                onClick={() => {
                  setFilter('');
                  setFilterOpen(false);
                }}
                className="p-0.5 rounded text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0"
              >
                <X className="w-3 h-3" />
              </button>
            </div>
          )}
        </div>
      )}

      {/* Scrollable Tabs & Arc-Style Pinned Favorites Grid */}
      <div
        ref={listRef}
        className={`relative flex-1 overflow-y-auto py-2.5 space-y-1.5 rounded-lg transition-colors ${
          verticalTabsCollapsed ? 'px-1' : 'px-2'
        } ${
          externalDropPreview.active
            ? 'ring-2 ring-inset ring-accent bg-accent-soft/50'
            : ''
        }`}
      >
        {externalDropPreview.active && (
          <div
            aria-hidden="true"
            className="pointer-events-none absolute left-2 right-2 h-0.5 bg-accent rounded-full shadow-[0_0_8px_var(--aether-accent)] z-40"
            style={{
              top: `calc(${Math.max(0.02, Math.min(0.98, externalDropPreview.ratio ?? 0.5)) * 100}%)`,
            }}
          />
        )}
        {filter.trim() && filteredTabs.length === 0 && (
          <div className="px-2 py-6 text-center text-[11px] text-chrome-muted">
            {t('tabs.noFilterMatches')}
          </div>
        )}
        {settings.autoTabIslands && ungroupedDomains.length > 0 && !verticalTabsCollapsed && (
          <div className="flex justify-end px-1">
            <button
              type="button"
              onClick={regroupAllIslands}
              className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[11px] font-medium text-accent hover:bg-accent-soft transition-colors"
            >
              <Layers className="w-3 h-3" />
              <span>{t('islands.regroupAll')}</span>
            </button>
          </div>
        )}

        {!verticalTabsCollapsed && splitView.enabled && (() => {
          const leftTab = tabs.find((x) => x.id === splitView.leftTabId);
          const rightTab = tabs.find((x) => x.id === splitView.rightTabId);
          if (
            !leftTab ||
            !rightTab ||
            leftTab.workspaceId !== activeWorkspaceId ||
            rightTab.workspaceId !== activeWorkspaceId
          ) {
            return null;
          }
          const isSplitShowing = isSplitViewShowingForTab(splitView, activeTabId);
          return (
            <div className="mb-2 p-2 rounded-xl bg-[var(--aether-tonal-surface)] border border-chrome space-y-1.5">
              <div className="flex items-center justify-between gap-1.5 text-[11px]">
                <span className="inline-flex items-center gap-1 font-semibold text-chrome truncate">
                  <SplitSquareHorizontal className="w-3 h-3 text-[var(--aether-tonal-teal)] shrink-0" />
                  <span className="truncate">{t('shell.pairedSplitTitle')}</span>
                </span>
                <div className="flex items-center gap-1 shrink-0">
                  <span
                    className={`px-1.5 py-0.5 rounded font-semibold shrink-0 ${
                      isSplitShowing
                        ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                        : 'bg-[var(--aether-tonal-surface-high)] text-chrome-muted'
                    }`}
                  >
                    {isSplitShowing ? t('shell.pairedSplitActive') : t('split.pairedPaused')}
                  </span>
                  <button
                    type="button"
                    aria-label={t('split.exit')}
                    title={t('split.exit')}
                    onClick={() =>
                      void api.splitView
                        .disable()
                        .catch(() => showToast(t('common.actionFailed'), 'error'))
                    }
                    className="btn-ghost w-5 h-5 rounded-md text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)] shrink-0"
                  >
                    <X className="w-3 h-3" />
                  </button>
                </div>
              </div>
              <div className="space-y-1">
                {[leftTab, rightTab].map((paneTab) => (
                  <button
                    key={paneTab.id}
                    type="button"
                    onClick={() => void api.tabs.activate(paneTab.id)}
                    className={`w-full flex items-center gap-1.5 px-1.5 py-1 rounded-md text-[11px] text-left transition-colors ${
                      paneTab.id === activeTabId
                        ? 'bg-[var(--aether-tonal-surface-lowest)] text-chrome font-medium shadow-sm'
                        : 'text-chrome-secondary hover:bg-chrome-hover/60'
                    }`}
                  >
                    <SiteFavicon
                      src={paneTab.favicon}
                      className="w-3 h-3 rounded-sm object-contain shrink-0"
                    />
                    <span className="truncate flex-1">{paneTab.title || paneTab.url}</span>
                  </button>
                ))}
              </div>
            </div>
          );
        })()}

        {!verticalTabsCollapsed && (
          <div className="flex items-center justify-between px-1.5 pb-1">
            <span className="text-[11px] font-semibold tracking-wider text-chrome-muted uppercase">
              {capabilities.essentialsAndTodayEnabled ? t('spaces.today') : t('shell.openTabsHeading')}
            </span>
            <div className="flex items-center gap-1">
              {capabilities.essentialsAndTodayEnabled && (
                <>
                  <button
                    type="button"
                    aria-label={t('spaces.archiveToday')}
                    title={t('spaces.archiveToday')}
                    onClick={() => void handleArchiveToday()}
                    className="btn-ghost px-1.5 h-5 rounded text-[10px] text-chrome-muted hover:text-chrome gap-1"
                  >
                    <Archive className="w-3 h-3" />
                  </button>
                  <button
                    type="button"
                    aria-expanded={archivedDrawerOpen}
                    aria-label={`${t('spaces.today')} · ${t('tabs.reopenClosed')}`}
                    title={t('tabs.reopenClosed')}
                    onClick={() => void handleToggleArchivedDrawer()}
                    className={`btn-ghost px-1.5 h-5 rounded text-[10px] ${
                      archivedDrawerOpen ? 'bg-accent-soft text-accent' : 'text-chrome-muted hover:text-chrome'
                    }`}
                  >
                    <RotateCcw className="w-3 h-3" />
                  </button>
                </>
              )}
              <span className="font-mono text-[10.5px] tabular-nums text-chrome-muted">
                {baseStripTabs.length}
              </span>
            </div>
          </div>
        )}

        {!verticalTabsCollapsed && archivedDrawerOpen && (
          <div
            data-today-archived-drawer="true"
            className="mx-1 mb-2 p-2 rounded-xl bg-[var(--aether-tonal-surface)] border border-chrome space-y-1"
          >
            <div className="flex items-center justify-between text-[10px] font-semibold text-chrome-muted uppercase">
              <span>{t('tabs.reopenClosed')}</span>
              <span className="font-mono tabular-nums">{archivedEntries.length}</span>
            </div>
            {archivedEntries.length === 0 ? (
              <p className="text-[11px] text-chrome-muted py-1">{t('tabs.noFilterMatches')}</p>
            ) : (
              <div className="space-y-1 max-h-32 overflow-y-auto">
                {archivedEntries.slice(0, 8).map((entry, idx) => (
                  <button
                    key={`${entry.url}-${entry.closedAt}-${idx}`}
                    type="button"
                    onClick={() =>
                      void api.tabs.create({
                        url: entry.url,
                        workspaceId: entry.workspaceId,
                        activate: true,
                      })
                    }
                    className="w-full flex items-center gap-1.5 px-1.5 py-1 rounded-md text-[11px] text-left text-chrome-secondary hover:text-chrome hover:bg-chrome-hover"
                  >
                    <SiteFavicon
                      src={entry.favicon}
                      className="w-3 h-3 rounded-sm object-contain shrink-0"
                    />
                    <span className="truncate flex-1">{entry.title || entry.url}</span>
                  </button>
                ))}
              </div>
            )}
          </div>
        )}

        <div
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
          className="space-y-1.5"
        >
        {/* Global Essentials 4-col Dock */}
        {essentialsTabs.length > 0 && (
          <div data-section="essentials" className="space-y-1 pb-2 border-b border-chrome">
            {!verticalTabsCollapsed && (
              <div className="px-1.5 text-[10px] font-semibold tracking-wider text-chrome-muted uppercase">
                {t('spaces.essentials')}
              </div>
            )}
            <div
              className={
                verticalTabsCollapsed
                  ? 'space-y-1.5'
                  : `grid grid-cols-4 ${isNarrowWidth ? 'gap-1' : 'gap-1.5'}`
              }
            >
              {essentialsTabs.map((tab) => (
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
                  variant="vertical"
                  collapsed={verticalTabsCollapsed}
                  favoriteTile={!verticalTabsCollapsed}
                  reducedMotion={ecoReducedMotion}
                  workspaceColorHex={workspaceColorById.get(tab.workspaceId)}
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
                    true,
                    'vertical',
                    pinnedIds
                  )}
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
          </div>
        )}

        {/* Workspace Pinned Section */}
        {pinnedTabs.length > 0 && (
          <div data-section="workspace-pinned" className="space-y-1 pb-2 border-b border-chrome">
            {!verticalTabsCollapsed && capabilities.essentialsAndTodayEnabled && (
              <div className="px-1.5 text-[10px] font-semibold tracking-wider text-chrome-muted uppercase">
                {t('spaces.pinned')}
              </div>
            )}
            <div
              className={
                verticalTabsCollapsed
                  ? 'space-y-1.5'
                  : `grid grid-cols-4 ${isNarrowWidth ? 'gap-1' : 'gap-1.5'}`
              }
            >
              {pinnedTabs.map((tab) => (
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
                  variant="vertical"
                  collapsed={verticalTabsCollapsed}
                  favoriteTile={!verticalTabsCollapsed}
                  reducedMotion={ecoReducedMotion}
                  workspaceColorHex={workspaceColorById.get(tab.workspaceId)}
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
                    true,
                    'vertical',
                    pinnedIds
                  )}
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
          </div>
        )}

        {/* Nested & Live Folders Tree (up to visual depth 4) */}
        {(capabilities.nestedAndLiveFoldersEnabled || folderTree.length > 0) && (
          <div data-section="folders" className="space-y-1">
            {!verticalTabsCollapsed && capabilities.nestedAndLiveFoldersEnabled && (
              <div className="flex items-center justify-between px-1.5">
                <div className="flex items-center gap-1">
                  <button
                    type="button"
                    aria-label={t('spaces.newFolder')}
                    title={t('spaces.newFolder')}
                    onClick={() =>
                      setCreatingFolderKind((k) => (k === 'folder' ? null : 'folder'))
                    }
                    className="btn-ghost px-1.5 h-5 rounded text-[10px] text-chrome-muted hover:text-chrome gap-1"
                  >
                    <FolderPlus className="w-3 h-3" />
                    <span>{t('spaces.newFolder')}</span>
                  </button>
                  <button
                    type="button"
                    aria-label={t('spaces.newLiveFolder')}
                    title={t('spaces.newLiveFolder')}
                    onClick={() => setCreatingFolderKind((k) => (k === 'live' ? null : 'live'))}
                    className="btn-ghost px-1.5 h-5 rounded text-[10px] text-chrome-muted hover:text-chrome gap-1"
                  >
                    <Rss className="w-3 h-3" />
                  </button>
                </div>
              </div>
            )}

            {!verticalTabsCollapsed && creatingFolderKind && (
              <form
                onSubmit={(e) => void handleCreateFolder(e)}
                className="mx-1 p-2 rounded-xl bg-[var(--aether-tonal-surface)] border border-chrome space-y-1.5"
              >
                <input
                  autoFocus
                  aria-label={t('spaces.folderPlaceholder')}
                  value={newFolderName}
                  onChange={(e) => setNewFolderName(e.target.value)}
                  placeholder={t('spaces.folderPlaceholder')}
                  className="aether-input w-full px-2 py-1 text-[11px]"
                />
                {creatingFolderKind === 'live' && (
                  <input
                    aria-label={t('spaces.liveFeedUrl')}
                    value={newLiveFeedUrl}
                    onChange={(e) => setNewLiveFeedUrl(e.target.value)}
                    placeholder={t('spaces.liveFeedUrl')}
                    className="aether-input w-full px-2 py-1 text-[11px] font-mono"
                  />
                )}
                <div className="flex items-center justify-end gap-1">
                  <button
                    type="button"
                    onClick={() => setCreatingFolderKind(null)}
                    className="px-2 py-0.5 rounded text-[10.5px] text-chrome-muted hover:text-chrome"
                  >
                    {t('common.cancel')}
                  </button>
                  <button
                    type="submit"
                    className="px-2 py-0.5 rounded bg-accent text-[var(--aether-accent-fg)] text-[10.5px] font-semibold"
                  >
                    {t('common.save')}
                  </button>
                </div>
              </form>
            )}

            {(() => {
              const renderFolderNode = (node: TabFolderTreeNode): React.ReactNode => {
                const folder = node.folder;
                const folderTabs = getTabsInFolder(filteredTabs, folder.id);
                const isLive = Boolean(folder.liveConfig?.enabled);
                const unreadCount = isLive
                  ? Math.max(folderTabs.length, folder.liveConfig?.maxItems ?? 0)
                  : folderTabs.length;
                const folderHex = folder.color
                  ? getGroupColorHex(folder.color as never)
                  : 'var(--aether-accent)';
                return (
                  <div
                    key={folder.id}
                    data-folder-id={folder.id}
                    data-folder-depth={node.visualDepth}
                    style={
                      !verticalTabsCollapsed && node.visualDepth > 0
                        ? { paddingLeft: `${node.visualDepth * 12}px` }
                        : undefined
                    }
                    className="space-y-1"
                  >
                    <button
                      type="button"
                      aria-expanded={!folder.collapsed}
                      onClick={() =>
                        void api.folders?.upsert({ ...folder, collapsed: !folder.collapsed })
                      }
                      title={isLive && folder.liveConfig ? folder.liveConfig.feedUrl : folder.name}
                      className={`flex items-center gap-1.5 w-full px-2 py-1 rounded-[8px] border border-chrome bg-[var(--aether-tonal-surface)]/80 text-[11px] font-semibold text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors ${
                        verticalTabsCollapsed ? 'justify-center px-0 w-9 mx-auto' : ''
                      }`}
                    >
                      {!verticalTabsCollapsed &&
                        (folder.collapsed ? (
                          <ChevronRight className="w-3 h-3 text-chrome-muted shrink-0" />
                        ) : (
                          <ChevronDown className="w-3 h-3 text-chrome-muted shrink-0" />
                        ))}
                      {isLive ? (
                        <Rss
                          className="w-3.5 h-3.5 shrink-0"
                          style={{ color: folderHex }}
                        />
                      ) : (
                        <Folder
                          className="w-3.5 h-3.5 shrink-0"
                          style={{ color: folderHex }}
                        />
                      )}
                      {!verticalTabsCollapsed && (
                        <>
                          <span className="truncate flex-1 text-left">{folder.name}</span>
                          {unreadCount > 0 && (
                            <span
                              data-folder-badge={isLive ? 'live' : 'count'}
                              className={`px-1.5 py-0.5 rounded-full text-[10px] font-mono tabular-nums shrink-0 ${
                                isLive
                                  ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                                  : 'bg-[var(--aether-tonal-surface-lowest)] text-chrome-muted'
                              }`}
                            >
                              {unreadCount}
                            </span>
                          )}
                        </>
                      )}
                    </button>
                    {!folder.collapsed && (
                      <>
                        {folderTabs.map((tab) => (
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
                            variant="vertical"
                            collapsed={verticalTabsCollapsed}
                            reducedMotion={ecoReducedMotion}
                            workspaceColorHex={workspaceColorById.get(tab.workspaceId)}
                            unifiedMode={isUnifiedStrip}
                            onActivate={handleActivate}
                            onMultiSelect={handleMultiSelect}
                            onClose={handleClose}
                            onToggleMute={handleToggleMute}
                            onContextMenu={handleContextMenu}
                            onPointerDownTab={handleTabPointerDown}
                            isDragging={dragState?.tabId === tab.id}
                            isDetaching={dragState?.tabId === tab.id && dragState.isDetaching}
                            dragStyle={VERTICAL_ROW_CONTAINMENT}
                            dropIndicator={null}
                            onHoverStart={handleHoverStart}
                            onHoverEnd={handleHoverEnd}
                          />
                        ))}
                        {node.children.map((child) => renderFolderNode(child))}
                      </>
                    )}
                  </div>
                );
              };
              return folderTree.map((node) => renderFolderNode(node));
            })()}
          </div>
        )}

        {/* Ordered Groups, Single Ungrouped Tabs, and Auto Tab Islands */}
        {verticalUnpinnedEntries.map((entry) => {
          if (entry.kind === 'group') {
            const group = entry.group;
            const groupTabs = entry.tabs;
            const isGroupCollapsed = entry.collapsed;
            const hex = getGroupColorHex(group.color);
            const firstGroupTabId = !isGroupCollapsed ? groupTabs[0]?.id : undefined;
            const groupHeaderDragStyle =
              dragState &&
              !dragState.tab.isPinned &&
              !dragState.isDetaching &&
              firstGroupTabId &&
              dragState.tabId !== firstGroupTabId
                ? getTabDragTransformStyle(
                    dragState,
                    firstGroupTabId,
                    false,
                    'vertical',
                    visibleUnpinnedIds
                  )
                : undefined;

            return (
              <div key={entry.key} className="space-y-1">
                {verticalTabsCollapsed ? (
                  <button
                    type="button"
                    title={`${group.name} (${entry.totalCount})`}
                    aria-label={`${group.name} (${entry.totalCount})`}
                    aria-expanded={!isGroupCollapsed}
                    style={groupHeaderDragStyle}
                    onClick={() => api.groups.update(group.id, { collapsed: !group.collapsed })}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      e.stopPropagation();
                      setTabContextMenu(null);
                      setGroupContextMenu({ group, x: e.clientX, y: e.clientY });
                    }}
                    className="flex items-center justify-center gap-0.5 w-9 h-7 mx-auto rounded-lg hover:bg-chrome-hover transition-colors"
                  >
                    <span
                      className="w-2.5 h-2.5 rounded-full shrink-0"
                      style={{ backgroundColor: hex }}
                    />
                    <span className="text-[11px] font-bold text-chrome-muted tabular-nums">
                      {entry.totalCount}
                    </span>
                  </button>
                ) : (
                  <button
                    type="button"
                    aria-expanded={!isGroupCollapsed}
                    style={{
                      backgroundColor: `${hex}24`,
                      borderColor: `${hex}45`,
                      ...groupHeaderDragStyle,
                    }}
                    onClick={() => api.groups.update(group.id, { collapsed: !group.collapsed })}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      e.stopPropagation();
                      setTabContextMenu(null);
                      setGroupContextMenu({ group, x: e.clientX, y: e.clientY });
                    }}
                    className="flex items-center gap-1.5 w-full px-2 py-1 rounded-[8px] border text-[11px] font-semibold text-chrome hover:opacity-90 transition-opacity"
                  >
                    {isGroupCollapsed ? (
                      <ChevronRight className="w-3 h-3 text-chrome-muted shrink-0" />
                    ) : (
                      <ChevronDown className="w-3 h-3 text-chrome-muted shrink-0" />
                    )}
                    <span className="w-2 h-2 rounded-full shrink-0" style={{ backgroundColor: hex }} />
                    <span className="truncate flex-1 text-left">{group.name}</span>
                    <span className="text-[11px] text-chrome-muted tabular-nums">{entry.totalCount}</span>
                  </button>
                )}
                {!isGroupCollapsed &&
                  groupTabs.map((tab) => (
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
                      variant="vertical"
                      collapsed={verticalTabsCollapsed}
                      reducedMotion={ecoReducedMotion}
                      groupColorHex={hex}
                      workspaceColorHex={workspaceColorById.get(tab.workspaceId)}
                      unifiedMode={isUnifiedStrip}
                      onActivate={handleActivate}
                      onMultiSelect={handleMultiSelect}
                      onClose={handleClose}
                      onToggleMute={handleToggleMute}
                      onContextMenu={handleContextMenu}
                      onPointerDownTab={handleTabPointerDown}
                      isDragging={dragState?.tabId === tab.id}
                      isDetaching={dragState?.tabId === tab.id && dragState.isDetaching}
                      dragStyle={
                        getTabDragTransformStyle(
                          dragState,
                          tab.id,
                          false,
                          'vertical',
                          visibleUnpinnedIds
                        ) ?? VERTICAL_ROW_CONTAINMENT
                      }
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
          }

          if (entry.kind === 'single') {
            const tab = entry.tab;
            return (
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
                variant="vertical"
                collapsed={verticalTabsCollapsed}
                reducedMotion={ecoReducedMotion}
                workspaceColorHex={workspaceColorById.get(tab.workspaceId)}
                unifiedMode={isUnifiedStrip}
                onActivate={handleActivate}
                onMultiSelect={handleMultiSelect}
                onClose={handleClose}
                onToggleMute={handleToggleMute}
                onContextMenu={handleContextMenu}
                onPointerDownTab={handleTabPointerDown}
                isDragging={dragState?.tabId === tab.id}
                isDetaching={dragState?.tabId === tab.id && dragState.isDetaching}
                dragStyle={
                  getTabDragTransformStyle(
                    dragState,
                    tab.id,
                    false,
                    'vertical',
                    visibleUnpinnedIds
                  ) ?? VERTICAL_ROW_CONTAINMENT
                }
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

          const hasActive = entry.tabs.some((x) => x.id === activeTabId);
          const isCollapsed = Boolean(collapsedDomains[entry.islandKey]) && !hasActive;
          const shortLabel = entry.islandKey.split('.')[0] || entry.islandKey;
          const firstIslandTabId = !isCollapsed || verticalTabsCollapsed ? entry.tabs[0]?.id : undefined;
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
                  'vertical',
                  visibleUnpinnedIds
                )
              : undefined;

          return (
            <div
              key={entry.key}
              className={`space-y-1 rounded-[10px] border ${
                verticalTabsCollapsed ? 'p-0.5' : 'p-1'
              }`}
              style={{
                backgroundColor: `${entry.colorHex}14`,
                borderColor: `${entry.colorHex}45`,
              }}
            >
              {!verticalTabsCollapsed && (
                <div
                  className="flex items-center gap-1 px-1.5 py-0.5 rounded-[7px] border"
                  style={{
                    backgroundColor: `${entry.colorHex}24`,
                    borderColor: `${entry.colorHex}45`,
                    ...islandHeaderDragStyle,
                  }}
                >
                  <button
                    type="button"
                    aria-expanded={!isCollapsed}
                    title={`${isCollapsed ? t('islands.expand') : t('islands.collapse')}: ${entry.islandKey} (${entry.tabs.length})`}
                    onClick={() => toggleIslandCollapsed(entry.islandKey)}
                    className="flex items-center gap-1.5 flex-1 min-w-0 text-left text-[11px] font-semibold text-chrome hover:text-accent"
                  >
                    {isCollapsed ? (
                      <ChevronRight className="w-3 h-3 text-chrome-muted shrink-0" />
                    ) : (
                      <ChevronDown className="w-3 h-3 text-chrome-muted shrink-0" />
                    )}
                    <span
                      className="w-2 h-2 rounded-full shrink-0"
                      style={{ backgroundColor: entry.colorHex }}
                    />
                    <span className="truncate capitalize">{shortLabel}</span>
                    <span className="text-[11px] text-chrome-muted tabular-nums shrink-0">
                      {entry.tabs.length}
                    </span>
                  </button>
                  <button
                    type="button"
                    aria-label={t('islands.ungroup')}
                    title={t('islands.ungroup')}
                    onClick={(e) => {
                      e.stopPropagation();
                      ungroupIslandDomain(entry.islandKey);
                    }}
                    className="p-0.5 rounded text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0"
                  >
                    <X className="w-3 h-3" />
                  </button>
                </div>
              )}

              {(!isCollapsed || verticalTabsCollapsed) &&
                entry.tabs.map((tab) => (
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
                    variant="vertical"
                    collapsed={verticalTabsCollapsed}
                    reducedMotion={ecoReducedMotion}
                    islandColorHex={entry.colorHex}
                    workspaceColorHex={workspaceColorById.get(tab.workspaceId)}
                    unifiedMode={isUnifiedStrip}
                    onActivate={handleActivate}
                    onMultiSelect={handleMultiSelect}
                    onClose={handleClose}
                    onToggleMute={handleToggleMute}
                    onContextMenu={handleContextMenu}
                    onPointerDownTab={handleTabPointerDown}
                    isDragging={dragState?.tabId === tab.id}
                    isDetaching={dragState?.tabId === tab.id && dragState.isDetaching}
                    dragStyle={
                      getTabDragTransformStyle(
                        dragState,
                        tab.id,
                        false,
                        'vertical',
                        visibleUnpinnedIds
                      ) ?? VERTICAL_ROW_CONTAINMENT
                    }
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
        </div>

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
          {!verticalTabsCollapsed && (
            <>
              <span className="truncate">{t('tabs.newTab')}</span>
              <span className="ml-auto font-mono text-[11px] text-chrome-muted bg-[var(--aether-tonal-surface)] px-1.5 py-0.5 rounded shrink-0">
                Ctrl+T
              </span>
            </>
          )}
        </button>
      </div>

      {/* Live Now Playing Mini-Card & Quick Action Row */}
      {nowPlayingTab && (
        <div
          className={`border-t border-chrome ${
            verticalTabsCollapsed ? 'px-1.5 py-1.5 flex justify-center' : 'px-2 py-1.5'
          }`}
        >
          {verticalTabsCollapsed ? (
            <button
              type="button"
              aria-label={t('media.title')}
              aria-expanded={activePopover === 'media'}
              title={`${nowPlayingTab.title || nowPlayingTab.url} — ${t('media.title')}`}
              onClick={() => setActivePopover(activePopover === 'media' ? 'none' : 'media')}
              className="btn-ghost w-9 h-8 bg-accent-soft text-accent"
            >
              <Headphones className="w-4 h-4" />
            </button>
          ) : (
            <div className="surface-specular flex items-center gap-2 p-2 rounded-xl bg-chrome-bg/90 border border-chrome">
              <button
                type="button"
                onClick={() => handleActivate(nowPlayingTab.id)}
                className="flex items-center gap-2 flex-1 min-w-0 text-left"
              >
                <span className="w-7 h-7 rounded-lg bg-chrome-surface border border-chrome flex items-center justify-center shrink-0">
                  <SiteFavicon
                    src={nowPlayingTab.favicon}
                    className="w-3.5 h-3.5 rounded-sm object-contain"
                    fallback={<Globe className="w-3.5 h-3.5 text-accent" />}
                  />
                </span>
                <div className="min-w-0 flex-1">
                  <div className="text-[11px] font-semibold text-chrome truncate">
                    {nowPlayingTab.title || nowPlayingTab.url}
                  </div>
                  <div className="text-[11px] text-chrome-muted truncate">
                    {nowPlayingTab.mediaPaused
                      ? t('controlCenter.mediaPaused')
                      : t('controlCenter.mediaPlaying')}{' '}
                    · {getHostname(nowPlayingTab.url)}
                  </div>
                </div>
              </button>
              <div className="flex items-center gap-0.5 shrink-0">
                <button
                  type="button"
                  aria-label={nowPlayingTab.mediaPaused ? t('media.play') : t('media.pause')}
                  title={nowPlayingTab.mediaPaused ? t('media.play') : t('media.pause')}
                  onClick={() =>
                    void api.media
                      .control(nowPlayingTab.id, nowPlayingTab.mediaPaused ? 'play' : 'pause')
                      .catch(() => showToast(t('common.actionFailed'), 'error'))
                  }
                  className="btn-ghost w-7 h-7 bg-accent-soft text-accent"
                >
                  {nowPlayingTab.mediaPaused ? (
                    <Play className="w-3.5 h-3.5" />
                  ) : (
                    <Pause className="w-3.5 h-3.5" />
                  )}
                </button>
                <button
                  type="button"
                  aria-label={nowPlayingTab.isMuted ? t('media.unmute') : t('media.mute')}
                  title={nowPlayingTab.isMuted ? t('media.unmute') : t('media.mute')}
                  onClick={() => void handleToggleMute(nowPlayingTab.id)}
                  className="btn-ghost w-7 h-7"
                >
                  {nowPlayingTab.isMuted ? (
                    <VolumeX className="w-3.5 h-3.5 text-[var(--aether-danger-fg)]" />
                  ) : (
                    <Volume2 className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />
                  )}
                </button>
              </div>
            </div>
          )}
        </div>
      )}

      {/* Isolated Shield Telemetry Strip */}
      {!verticalTabsCollapsed && <VerticalRailShieldStrip />}

      {/* Clean Unified Bottom Footer (36px) */}
      <div className="h-[36px] px-2 border-t border-chrome flex items-center justify-between gap-1 shrink-0">
        <button
          type="button"
          onClick={async () => {
            try {
              const count = await api.tabs.hibernateInactive();
              showToast(
                count > 0 ? `${count} ${t('tabs.hibernated')}` : t('eco.hibernateNow'),
                'success'
              );
            } catch {
              showToast(t('common.actionFailed'), 'error');
            }
          }}
          aria-label={t('tabs.sleepIdle')}
          title={t('eco.hibernateNow')}
          className={`btn-ghost h-7 gap-1.5 text-[11px] shrink-0 ${
            verticalTabsCollapsed ? 'w-9 mx-auto' : isNarrowWidth ? 'w-7 px-0' : 'px-2 min-w-0'
          }`}
        >
          <Moon className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0" />
          {!verticalTabsCollapsed && (
            <span className={isNarrowWidth ? 'sr-only' : 'truncate'}>
              {hibernatedCount > 0 ? `${t('tabs.sleepIdle')} (${hibernatedCount})` : t('tabs.sleepIdle')}
            </span>
          )}
        </button>

        {!verticalTabsCollapsed && (
          <button
            type="button"
            aria-label={t('menu.settings')}
            title={t('menu.settings')}
            onClick={() => openInternalPage('settings')}
            className="btn-ghost w-7 h-7 shrink-0"
          >
            <Settings className="w-3.5 h-3.5" />
          </button>
        )}
      </div>

      {/* Drag-to-resize handle on right edge when expanded */}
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
            setWidthPx(nextWidth);
            try {
              localStorage.setItem(VERTICAL_WIDTH_KEY, String(nextWidth));
            } catch {
              // ignore
            }
            window.dispatchEvent(new CustomEvent('aether:sync-insets'));
            invalidateCutouts?.();
          }}
          onDoubleClick={() => {
            setWidthPx(DEFAULT_VERTICAL_WIDTH);
            try {
              localStorage.setItem(VERTICAL_WIDTH_KEY, String(DEFAULT_VERTICAL_WIDTH));
            } catch {
              // ignore
            }
            window.dispatchEvent(new CustomEvent('aether:sync-insets'));
            invalidateCutouts?.();
          }}
          onPointerDown={handleResizePointerDown}
          className={`absolute top-2 bottom-2 -right-[3px] w-[6px] rounded-full cursor-col-resize z-20 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:bg-accent/65 ${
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
    </aside>
  );
});

VerticalTabBar.displayName = 'VerticalTabBar';
