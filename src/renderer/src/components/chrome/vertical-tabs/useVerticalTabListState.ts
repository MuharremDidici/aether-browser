import { useCallback, useEffect, useMemo, useRef } from 'react';
import type React from 'react';
import type { SplitViewState, Tab, TabFolder, TabGroup, Workspace } from '@shared/types';
import { moveTabByOffset } from '../../../hooks/useTabDrag';
import {
  buildTabFolderTree,
  getEssentialsTabs,
  getVisibleTabStripTabs,
  getWorkspacePinnedTabs,
  useTabIslands,
} from '../../../store/tabIslands';
import { useApi } from '../../../store/useBrowserStore';
import { fireAndForgetIpc } from '../../../utils/ipcHelpers';
import { getSplitPaneTabIds } from '../../../utils/splitView';
import { getGroupColorHex, normalizeHexColor } from '../../../utils/theme';
import { pruneTabSelection } from '../../TabItem';
import { buildVerticalUnpinnedEntries, computeVisibleUnpinnedIds } from './types';

export interface PairedSplitTabs {
  leftTab: Tab;
  rightTab: Tab;
}

interface UseVerticalTabListStateOptions {
  tabs: Tab[];
  workspaceTabs: Tab[];
  tabFolders: TabFolder[] | undefined;
  tabStripScope: string | undefined;
  settingsTabStripScope: string | undefined;
  lockedWorkspaceIds: string[] | undefined;
  tabGroups: TabGroup[];
  workspaces: Workspace[];
  activeWorkspace: Workspace | null;
  activeWorkspaceId: string;
  activeTabId: string | null;
  splitView?: SplitViewState;
  autoTabIslands: boolean;
  filter: string;
  verticalTabsCollapsed: boolean;
  ecoReducedMotion: boolean;
  listRef: React.RefObject<HTMLDivElement | null>;
}

export function useVerticalTabListState({
  tabs,
  workspaceTabs,
  tabFolders,
  tabStripScope,
  settingsTabStripScope,
  lockedWorkspaceIds,
  tabGroups,
  workspaces,
  activeWorkspace,
  activeWorkspaceId,
  activeTabId,
  splitView,
  autoTabIslands,
  filter,
  verticalTabsCollapsed,
  ecoReducedMotion,
  listRef,
}: UseVerticalTabListStateOptions) {
  const api = useApi();
  const lastWheelWorkspaceSwitchRef = useRef<number>(0);

  const {
    ungroupedDomains,
    collapsedDomains,
    ungroupIslandDomain,
    regroupAllIslands,
    toggleIslandCollapsed,
  } = useTabIslands();

  const lockedIdSet = useMemo(() => new Set(lockedWorkspaceIds ?? []), [lockedWorkspaceIds]);
  const effectiveScope =
    settingsTabStripScope === 'unified' || tabStripScope === 'unified' ? 'unified' : 'workspace';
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
    pruneTabSelection(new Set(baseStripTabs.map((tab) => tab.id)));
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
  const pairedSplitTabs = useMemo<PairedSplitTabs | null>(() => {
    if (!splitView?.enabled || verticalTabsCollapsed) return null;
    const paneIds = getSplitPaneTabIds(splitView);
    const leftTab = tabs.find((x) => x.id === (paneIds[0] ?? splitView.leftTabId));
    const rightTab = tabs.find((x) => x.id === (paneIds[1] ?? splitView.rightTabId));
    if (
      !leftTab ||
      !rightTab ||
      leftTab.workspaceId !== activeWorkspaceId ||
      rightTab.workspaceId !== activeWorkspaceId
    ) {
      return null;
    }
    const q = filter.trim().toLowerCase();
    if (q) {
      const matches = paneIds.some((id) => {
        const pt = tabs.find((x) => x.id === id);
        return Boolean(
          pt && (pt.title.toLowerCase().includes(q) || pt.url.toLowerCase().includes(q))
        );
      });
      if (!matches) return null;
    }
    return { leftTab, rightTab };
  }, [splitView, verticalTabsCollapsed, tabs, activeWorkspaceId, filter]);

  const isPinnedOrInFolder = useCallback(
    (tab: Tab) =>
      tab.pinTier === 'essential' ||
      Boolean(tab.isPinned) ||
      tab.pinTier === 'workspace' ||
      Boolean(tab.folderId && folderIdSet.has(tab.folderId)),
    [folderIdSet]
  );

  const pairedSplitUnpinnedIds = useMemo(() => {
    const ids = new Set<string>();
    if (!pairedSplitTabs) return ids;
    if (!isPinnedOrInFolder(pairedSplitTabs.leftTab)) {
      ids.add(pairedSplitTabs.leftTab.id);
    }
    if (!isPinnedOrInFolder(pairedSplitTabs.rightTab)) {
      ids.add(pairedSplitTabs.rightTab.id);
    }
    return ids;
  }, [pairedSplitTabs, isPinnedOrInFolder]);

  const unpinnedTabs = useMemo(
    () =>
      filteredTabs.filter(
        (tab) => !isPinnedOrInFolder(tab) && !pairedSplitUnpinnedIds.has(tab.id)
      ),
    [filteredTabs, isPinnedOrInFolder, pairedSplitUnpinnedIds]
  );
  const pinnedIds = useMemo(
    () => [...essentialsTabs.map((tab) => tab.id), ...pinnedTabs.map((tab) => tab.id)],
    [essentialsTabs, pinnedTabs]
  );
  const groupMap = useMemo(() => {
    const visibleWorkspaceIds = new Set<string>([activeWorkspaceId]);
    if (isUnifiedStrip) {
      for (const tab of baseStripTabs) {
        if (tab.workspaceId) visibleWorkspaceIds.add(tab.workspaceId);
      }
    }
    const map = new Map<string, TabGroup>();
    for (const g of tabGroups) {
      if (visibleWorkspaceIds.has(g.workspaceId)) map.set(g.id, g);
    }
    return map;
  }, [tabGroups, activeWorkspaceId, isUnifiedStrip, baseStripTabs]);

  const verticalUnpinnedEntries = useMemo(
    () =>
      buildVerticalUnpinnedEntries(
        unpinnedTabs,
        groupMap,
        filter,
        autoTabIslands,
        ungroupedDomains
      ),
    [unpinnedTabs, groupMap, filter, autoTabIslands, ungroupedDomains]
  );

  const visibleUnpinnedIds = useMemo(
    () =>
      computeVisibleUnpinnedIds(
        verticalUnpinnedEntries,
        activeTabId,
        collapsedDomains,
        verticalTabsCollapsed
      ),
    [verticalUnpinnedEntries, activeTabId, collapsedDomains, verticalTabsCollapsed]
  );

  const pairedSplitNavIds = useMemo(() => {
    if (!pairedSplitTabs) return [];
    const ids: string[] = [];
    if (pairedSplitUnpinnedIds.has(pairedSplitTabs.leftTab.id)) {
      ids.push(pairedSplitTabs.leftTab.id);
    }
    if (pairedSplitUnpinnedIds.has(pairedSplitTabs.rightTab.id)) {
      ids.push(pairedSplitTabs.rightTab.id);
    }
    return ids;
  }, [pairedSplitTabs, pairedSplitUnpinnedIds]);

  const todayTabCount = pairedSplitNavIds.length + unpinnedTabs.length;

  const allVisibleTabIds = useMemo(
    () => [...pinnedIds, ...pairedSplitNavIds, ...visibleUnpinnedIds],
    [pinnedIds, pairedSplitNavIds, visibleUnpinnedIds]
  );
  const focusableTabId = useMemo(
    () =>
      activeTabId && allVisibleTabIds.includes(activeTabId)
        ? activeTabId
        : (allVisibleTabIds[0] ?? null),
    [activeTabId, allVisibleTabIds]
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

  const cycleWorkspaceByWheel = useCallback(
    (e: React.WheelEvent<HTMLElement>) => {
      if (workspaces.length < 2) return;
      const now = Date.now();
      if (now - lastWheelWorkspaceSwitchRef.current < 180) return;
      lastWheelWorkspaceSwitchRef.current = now;
      const idx = workspaces.findIndex((w) => w.id === activeWorkspaceId);
      if (idx === -1) return;
      const next =
        workspaces[(idx + (e.deltaY > 0 ? 1 : -1) + workspaces.length) % workspaces.length];
      if (next && next.id !== activeWorkspaceId) {
        fireAndForgetIpc(api.workspaces.switch(next.id), {
          label: 'useVerticalTabListState.cycleWorkspace',
        });
      }
    },
    [workspaces, activeWorkspaceId, api]
  );

  useEffect(() => {
    const container = listRef.current;
    if (!container || !activeTabId) return;
    const activeEl = container.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]');
    activeEl?.scrollIntoView({
      behavior: ecoReducedMotion ? 'auto' : 'smooth',
      block: 'nearest',
    });
  }, [activeTabId, workspaceTabs.length, ecoReducedMotion, listRef]);

  return {
    baseStripTabs,
    filteredTabs,
    essentialsTabs,
    pinnedTabs,
    pinnedIds,
    workspaceFoldersCount: workspaceFolders.length,
    folderTree,
    workspaceColorById,
    pairedSplitTabs,
    verticalUnpinnedEntries,
    visibleUnpinnedIds,
    todayTabCount,
    allVisibleTabIds,
    focusableTabId,
    isUnifiedStrip,
    hibernatedCount,
    nowPlayingTab,
    ungroupedDomains,
    collapsedDomains,
    ungroupIslandDomain,
    regroupAllIslands,
    toggleIslandCollapsed,
    cycleWorkspaceByWheel,
  };
}

export function handleVerticalTabListKeyDown(
  e: React.KeyboardEvent<HTMLDivElement>,
  container: HTMLDivElement | null,
  actions?: {
    tabs: readonly Tab[];
    onReorder?: (fromId: string, toId: string, placeAfter: boolean) => void | Promise<void>;
    onClose?: (tabId: string) => void | Promise<unknown>;
  }
): void {
  if (!container) return;
  const current = (e.target as HTMLElement | null)?.closest<HTMLElement>('[role="tab"]');
  if (!current) return;
  const currentTabId = current.closest<HTMLElement>('[data-tab-id]')?.dataset.tabId;

  // UX-04: Delete closes the focused non-pinned tab
  if (e.key === 'Delete' && currentTabId && actions?.onClose) {
    const targetTab = actions.tabs.find((item) => item.id === currentTabId);
    if (targetTab && !targetTab.isPinned) {
      e.preventDefault();
      void actions.onClose(targetTab.id);
    }
    return;
  }

  // UX-04: Alt+Shift+ArrowUp/Down reorders the focused tab within its pin tier
  if (
    e.altKey &&
    e.shiftKey &&
    (e.key === 'ArrowUp' || e.key === 'ArrowDown') &&
    currentTabId &&
    actions?.onReorder
  ) {
    e.preventDefault();
    const offset = e.key === 'ArrowDown' ? 1 : -1;
    moveTabByOffset(actions.tabs, currentTabId, offset, actions.onReorder);
    return;
  }

  if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown' && e.key !== 'Home' && e.key !== 'End') {
    return;
  }
  const els = Array.from(container.querySelectorAll<HTMLElement>('[role="tab"]'));
  if (els.length === 0) return;
  const idx = els.indexOf(current);
  if (idx === -1) return;
  e.preventDefault();
  const nextIdx =
    e.key === 'ArrowDown'
      ? (idx + 1) % els.length
      : e.key === 'ArrowUp'
        ? (idx - 1 + els.length) % els.length
        : e.key === 'Home'
          ? 0
          : els.length - 1;
  els[nextIdx]?.focus();
}
