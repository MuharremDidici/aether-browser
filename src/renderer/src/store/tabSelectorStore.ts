import { createContext, use, useContext, useRef, useSyncExternalStore } from 'react';
import type React from 'react';
import { DEFAULT_WORKSPACES } from '@shared/constants';
import type {
  GlanceState,
  ReaderModeContent,
  SplitViewState,
  Tab,
  TabFolder,
  TabGroup,
  Workspace,
} from '@shared/types';
import type { SiteSecurityInfo } from '@shared/security-types';
import { getHostname, isInternalUrl } from '../utils/format';
import type {
  ActivePopover,
  ActiveTabContextValue,
  ExtendedSidebarPanel,
  OverlayContextValue,
  OverlayCoreContextValue,
  SiteSecurityContextValue,
  TabContextMenuState,
  TabsCoreContextValue,
  TabsListContextValue,
} from './types';

// ---------------------------------------------------------------------------
// Summary Types, Builders & Equality Helpers
// ---------------------------------------------------------------------------

export interface WorkspaceSummary {
  activeWorkspaceId: string;
  activeWorkspace: Workspace | null;
  workspaces: Workspace[];
  lockedWorkspaceIds: string[];
  tabStripScope: 'workspace' | 'unified';
}

export interface ActiveTabSummary {
  id: string;
  url: string;
  title: string;
  favicon: string;
  workspaceId: string;
  isPrivate: boolean;
  isLoading: boolean;
  isInternal: boolean;
}

export interface ActiveTabMeta {
  id: string;
  url: string;
  title: string;
  loading: boolean;
  isLoading: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
  favicon: string;
  workspaceId: string;
  isPrivate: boolean;
  isInternal: boolean;
  isPinned: boolean;
  isMuted: boolean;
  isAudible: boolean;
  isHibernated: boolean;
  zoomFactor: number;
  blockedCount: number;
  security: SiteSecurityInfo | null;
  securityState: SiteSecurityInfo['state'] | null;
}

export type HostFaviconMap = Record<string, string>;

function areStringArraysEqual(a: readonly string[], b: readonly string[]): boolean {
  if (a === b) return true;
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

export function isWorkspaceSummaryEqual(a: WorkspaceSummary, b: WorkspaceSummary): boolean {
  return (
    a.activeWorkspaceId === b.activeWorkspaceId &&
    a.activeWorkspace === b.activeWorkspace &&
    a.workspaces === b.workspaces &&
    a.tabStripScope === b.tabStripScope &&
    areStringArraysEqual(a.lockedWorkspaceIds, b.lockedWorkspaceIds)
  );
}

export function buildActiveTabSummary(tab: Tab | null): ActiveTabSummary | null {
  if (!tab) return null;
  return {
    id: tab.id,
    url: tab.url,
    title: tab.title,
    favicon: tab.favicon,
    workspaceId: tab.workspaceId,
    isPrivate: Boolean(tab.isPrivate),
    isLoading: Boolean(tab.isLoading),
    isInternal: isInternalUrl(tab.url),
  };
}

export function isActiveTabSummaryEqual(
  a: ActiveTabSummary | null,
  b: ActiveTabSummary | null
): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  return (
    a.id === b.id &&
    a.url === b.url &&
    a.title === b.title &&
    a.favicon === b.favicon &&
    a.workspaceId === b.workspaceId &&
    a.isPrivate === b.isPrivate &&
    a.isLoading === b.isLoading &&
    a.isInternal === b.isInternal
  );
}

export function buildActiveTabMeta(
  tab: Tab | null,
  security: SiteSecurityInfo | null = null
): ActiveTabMeta | null {
  if (!tab) return null;
  const isLoading = Boolean(tab.isLoading);
  return {
    id: tab.id,
    url: tab.url,
    title: tab.title,
    loading: isLoading,
    isLoading,
    canGoBack: Boolean(tab.canGoBack),
    canGoForward: Boolean(tab.canGoForward),
    favicon: tab.favicon,
    workspaceId: tab.workspaceId,
    isPrivate: Boolean(tab.isPrivate),
    isInternal: isInternalUrl(tab.url),
    isPinned: Boolean(tab.isPinned),
    isMuted: Boolean(tab.isMuted),
    isAudible: Boolean(tab.isAudible),
    isHibernated: Boolean(tab.isHibernated),
    zoomFactor: tab.zoomFactor ?? 1,
    blockedCount: tab.blockedCount ?? 0,
    security,
    securityState: security?.state ?? null,
  };
}

export function isActiveTabMetaEqual(
  a: ActiveTabMeta | null,
  b: ActiveTabMeta | null
): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  return (
    a.id === b.id &&
    a.url === b.url &&
    a.title === b.title &&
    a.loading === b.loading &&
    a.canGoBack === b.canGoBack &&
    a.canGoForward === b.canGoForward &&
    a.favicon === b.favicon &&
    a.workspaceId === b.workspaceId &&
    a.isPrivate === b.isPrivate &&
    a.isInternal === b.isInternal &&
    a.isPinned === b.isPinned &&
    a.isMuted === b.isMuted &&
    a.isAudible === b.isAudible &&
    a.isHibernated === b.isHibernated &&
    Object.is(a.zoomFactor, b.zoomFactor) &&
    Object.is(a.blockedCount, b.blockedCount) &&
    a.security === b.security &&
    a.securityState === b.securityState
  );
}

export function areSplitViewsEqual(a: SplitViewState, b: SplitViewState): boolean {
  if (a === b) return true;
  if (
    a.enabled !== b.enabled ||
    a.leftTabId !== b.leftTabId ||
    a.rightTabId !== b.rightTabId ||
    a.activePane !== b.activePane ||
    !Object.is(a.ratio, b.ratio) ||
    a.layout !== b.layout ||
    !Object.is(a.secondaryRatio, b.secondaryRatio) ||
    !Object.is(a.crossRatio, b.crossRatio)
  ) {
    return false;
  }
  const aPanes = a.panes;
  const bPanes = b.panes;
  if (aPanes === bPanes) return true;
  if (!aPanes || !bPanes || aPanes.length !== bPanes.length) return false;
  for (let i = 0; i < aPanes.length; i += 1) {
    if (aPanes[i]?.tabId !== bPanes[i]?.tabId) return false;
  }
  return true;
}

export function buildHostFaviconMap(tabs: readonly Tab[]): HostFaviconMap {
  const next: HostFaviconMap = {};
  for (const tab of tabs) {
    if (!tab.favicon || !tab.url || isInternalUrl(tab.url)) continue;
    const host = getHostname(tab.url).toLowerCase();
    if (host && !next[host]) {
      next[host] = tab.favicon;
    }
  }
  return next;
}

export function areHostFaviconMapsEqual(a: HostFaviconMap, b: HostFaviconMap): boolean {
  if (a === b) return true;
  const aKeys = Object.keys(a);
  const bKeys = Object.keys(b);
  if (aKeys.length !== bKeys.length) return false;
  for (const key of aKeys) {
    if (a[key] !== b[key]) return false;
  }
  return true;
}

const DEFAULT_SPLIT_VIEW: SplitViewState = {
  enabled: false,
  leftTabId: null,
  rightTabId: null,
  activePane: 'left',
  ratio: 0.5,
};

const DEFAULT_GLANCE_STATE: GlanceState = {
  open: false,
  url: null,
  title: null,
  sourceTabId: null,
  workspaceId: null,
  loading: false,
};

const EMPTY_HOST_FAVICON_MAP: HostFaviconMap = {};
const EMPTY_TABS: Tab[] = [];
const EMPTY_GROUPS: TabGroup[] = [];
const EMPTY_FOLDERS: TabFolder[] = [];
const EMPTY_STRINGS: string[] = [];

const DEFAULT_WORKSPACE_ID = DEFAULT_WORKSPACES[0]?.id ?? 'ws-default';
const DEFAULT_WORKSPACE = DEFAULT_WORKSPACES[0] ?? null;

export interface TabSelectorState {
  ready: boolean;
  tabs: Tab[];
  workspaceTabs: Tab[];
  visibleTabs: Tab[];
  essentialsTabs: Tab[];
  workspacePinnedTabs: Tab[];
  todayTabs: Tab[];
  tabGroups: TabGroup[];
  tabFolders: TabFolder[];
  workspaces: Workspace[];
  activeWorkspaceId: string;
  activeWorkspace: Workspace | null;
  lockedWorkspaceIds: string[];
  tabStripScope: 'workspace' | 'unified';
  activeTabId: string | null;
  activeTab: Tab | null;
  activeSiteSecurity: SiteSecurityInfo | null;
  splitView: SplitViewState;
  uncleanShutdown: boolean;
  bootstrapError: string | null;
  workspaceSummary: WorkspaceSummary;
  activeTabSummary: ActiveTabSummary | null;
  activeTabMeta: ActiveTabMeta | null;
  hostFaviconMap: HostFaviconMap;
  hibernatedWorkspaceCount: number;
  hibernatedTotalCount: number;
}

export interface OverlaySelectorState {
  sidebarPanel: ExtendedSidebarPanel;
  verticalTabsCollapsed: boolean;
  glassDrawerOpen: boolean;
  activePopover: ActivePopover;
  commandPaletteOpen: boolean;
  findBarOpen: boolean;
  clearDataModalOpen: boolean;
  zenMode: boolean;
  visualSwitcherOpen: boolean;
  qrModalOpen: boolean;
  regionCaptureOpen: boolean;
  readerContent: ReaderModeContent | null;
  tabContextMenu: TabContextMenuState | null;
  hasOverlay: boolean;
  isFullscreen: boolean;
  glance: GlanceState;
}

function createInitialTabSelectorState(): TabSelectorState {
  return {
    ready: false,
    tabs: EMPTY_TABS,
    workspaceTabs: EMPTY_TABS,
    visibleTabs: EMPTY_TABS,
    essentialsTabs: EMPTY_TABS,
    workspacePinnedTabs: EMPTY_TABS,
    todayTabs: EMPTY_TABS,
    tabGroups: EMPTY_GROUPS,
    tabFolders: EMPTY_FOLDERS,
    workspaces: DEFAULT_WORKSPACES,
    activeWorkspaceId: DEFAULT_WORKSPACE_ID,
    activeWorkspace: DEFAULT_WORKSPACE,
    lockedWorkspaceIds: EMPTY_STRINGS,
    tabStripScope: 'workspace',
    activeTabId: null,
    activeTab: null,
    activeSiteSecurity: null,
    splitView: DEFAULT_SPLIT_VIEW,
    uncleanShutdown: false,
    bootstrapError: null,
    workspaceSummary: {
      activeWorkspaceId: DEFAULT_WORKSPACE_ID,
      activeWorkspace: DEFAULT_WORKSPACE,
      workspaces: DEFAULT_WORKSPACES,
      lockedWorkspaceIds: EMPTY_STRINGS,
      tabStripScope: 'workspace',
    },
    activeTabSummary: null,
    activeTabMeta: null,
    hostFaviconMap: EMPTY_HOST_FAVICON_MAP,
    hibernatedWorkspaceCount: 0,
    hibernatedTotalCount: 0,
  };
}

function createInitialOverlaySelectorState(): OverlaySelectorState {
  return {
    sidebarPanel: 'none',
    verticalTabsCollapsed: false,
    glassDrawerOpen: false,
    activePopover: 'none',
    commandPaletteOpen: false,
    findBarOpen: false,
    clearDataModalOpen: false,
    zenMode: false,
    visualSwitcherOpen: false,
    qrModalOpen: false,
    regionCaptureOpen: false,
    readerContent: null,
    tabContextMenu: null,
    hasOverlay: false,
    isFullscreen: false,
    glance: DEFAULT_GLANCE_STATE,
  };
}

/**
 * Shallow equality helper for object and array selector results.
 * Prevents unnecessary React re-renders when a selector derives an object whose field values
 * have not changed.
 */
export function shallowEqual<T>(a: T, b: T): boolean {
  if (Object.is(a, b)) return true;
  if (typeof a !== 'object' || a === null || typeof b !== 'object' || b === null) {
    return false;
  }
  if (Array.isArray(a) || Array.isArray(b)) {
    if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) return false;
    for (let i = 0; i < a.length; i += 1) {
      if (!Object.is(a[i], b[i])) return false;
    }
    return true;
  }
  const aRec = a as Record<string, unknown>;
  const bRec = b as Record<string, unknown>;
  const aKeys = Object.keys(aRec);
  const bKeys = Object.keys(bRec);
  if (aKeys.length !== bKeys.length) return false;
  for (const key of aKeys) {
    if (!Object.prototype.hasOwnProperty.call(bRec, key) || !Object.is(aRec[key], bRec[key])) {
      return false;
    }
  }
  return true;
}

// ---------------------------------------------------------------------------
// Static Constant Binding Markers (never trigger Context re-renders)
// ---------------------------------------------------------------------------

export const TabSelectorStoreContext = createContext<boolean>(false);
export const OverlaySelectorStoreContext = createContext<boolean>(false);

// ---------------------------------------------------------------------------
// Optional Legacy Context Fallback Registry (keeps module graph acyclic)
// ---------------------------------------------------------------------------

interface LegacySelectorFallbackContexts {
  TabsListContext: React.Context<TabsListContextValue | null>;
  ActiveTabContext: React.Context<ActiveTabContextValue | null>;
  TabsCoreContext: React.Context<TabsCoreContextValue | null>;
  SiteSecurityContext: React.Context<SiteSecurityContextValue | null>;
  OverlayContext: React.Context<OverlayContextValue | null>;
  OverlayCoreContext: React.Context<OverlayCoreContextValue | null>;
}

let legacyFallbackContexts: LegacySelectorFallbackContexts | null = null;

export function registerLegacySelectorFallbackContexts(
  contexts: LegacySelectorFallbackContexts
): void {
  legacyFallbackContexts = contexts;
}

// ---------------------------------------------------------------------------
// External Store 1: Tabs Selector Store
// ---------------------------------------------------------------------------

let tabState: TabSelectorState = createInitialTabSelectorState();
let tabStoreOwner: symbol | null = null;
const tabListeners = new Set<() => void>();

function emitTabStore(): void {
  for (const listener of tabListeners) {
    listener();
  }
}

export function subscribeTabSelectorStore(listener: () => void): () => void {
  tabListeners.add(listener);
  return () => {
    tabListeners.delete(listener);
  };
}

export function getTabSelectorSnapshot(): TabSelectorState {
  return tabState;
}

export interface TabSelectorSyncInput {
  ready: boolean;
  tabs: Tab[];
  workspaceTabs: Tab[];
  visibleTabs: Tab[];
  essentialsTabs: Tab[];
  workspacePinnedTabs: Tab[];
  todayTabs: Tab[];
  tabGroups: TabGroup[];
  tabFolders: TabFolder[];
  workspaces: Workspace[];
  activeWorkspaceId: string;
  activeWorkspace: Workspace | null;
  lockedWorkspaceIds: string[];
  tabStripScope: 'workspace' | 'unified';
  activeTabId: string | null;
  activeTab: Tab | null;
  activeSiteSecurity: SiteSecurityInfo | null;
  splitView: SplitViewState;
  uncleanShutdown: boolean;
  bootstrapError: string | null;
  workspaceSummary: WorkspaceSummary;
  activeTabSummary: ActiveTabSummary | null;
  hostFaviconMap: HostFaviconMap;
}

function countHibernated(list: readonly Tab[]): number {
  let count = 0;
  for (let i = 0; i < list.length; i += 1) {
    if (list[i]?.isHibernated) count += 1;
  }
  return count;
}

/**
 * Publishes the latest state snapshot from `TabsProvider` into the external selector store.
 * Preserves `activeTabMeta`, `splitView`, and `workspaceSummary` references across background
 * tab churn so subscribed components skip re-rendering.
 */
export function syncTabSelectorStore(owner: symbol, next: TabSelectorSyncInput): void {
  tabStoreOwner = owner;
  const candidateMeta = buildActiveTabMeta(next.activeTab, next.activeSiteSecurity);
  const stableMeta = isActiveTabMetaEqual(tabState.activeTabMeta, candidateMeta)
    ? tabState.activeTabMeta
    : candidateMeta;
  const stableSplit = areSplitViewsEqual(tabState.splitView, next.splitView)
    ? tabState.splitView
    : next.splitView;
  const stableWorkspaceSummary = isWorkspaceSummaryEqual(
    tabState.workspaceSummary,
    next.workspaceSummary
  )
    ? tabState.workspaceSummary
    : next.workspaceSummary;

  const hibernatedWorkspaceCount = countHibernated(next.workspaceTabs);
  const hibernatedTotalCount = countHibernated(next.tabs);

  if (
    tabState.ready === next.ready &&
    tabState.tabs === next.tabs &&
    tabState.workspaceTabs === next.workspaceTabs &&
    tabState.visibleTabs === next.visibleTabs &&
    tabState.essentialsTabs === next.essentialsTabs &&
    tabState.workspacePinnedTabs === next.workspacePinnedTabs &&
    tabState.todayTabs === next.todayTabs &&
    tabState.tabGroups === next.tabGroups &&
    tabState.tabFolders === next.tabFolders &&
    tabState.workspaces === next.workspaces &&
    tabState.activeWorkspaceId === next.activeWorkspaceId &&
    tabState.activeWorkspace === next.activeWorkspace &&
    tabState.lockedWorkspaceIds === next.lockedWorkspaceIds &&
    tabState.tabStripScope === next.tabStripScope &&
    tabState.activeTabId === next.activeTabId &&
    tabState.activeTab === next.activeTab &&
    tabState.activeSiteSecurity === next.activeSiteSecurity &&
    tabState.splitView === stableSplit &&
    tabState.uncleanShutdown === next.uncleanShutdown &&
    tabState.bootstrapError === next.bootstrapError &&
    tabState.workspaceSummary === stableWorkspaceSummary &&
    tabState.activeTabSummary === next.activeTabSummary &&
    tabState.activeTabMeta === stableMeta &&
    tabState.hostFaviconMap === next.hostFaviconMap &&
    tabState.hibernatedWorkspaceCount === hibernatedWorkspaceCount &&
    tabState.hibernatedTotalCount === hibernatedTotalCount
  ) {
    return;
  }

  tabState = {
    ready: next.ready,
    tabs: next.tabs,
    workspaceTabs: next.workspaceTabs,
    visibleTabs: next.visibleTabs,
    essentialsTabs: next.essentialsTabs,
    workspacePinnedTabs: next.workspacePinnedTabs,
    todayTabs: next.todayTabs,
    tabGroups: next.tabGroups,
    tabFolders: next.tabFolders,
    workspaces: next.workspaces,
    activeWorkspaceId: next.activeWorkspaceId,
    activeWorkspace: next.activeWorkspace,
    lockedWorkspaceIds: next.lockedWorkspaceIds,
    tabStripScope: next.tabStripScope,
    activeTabId: next.activeTabId,
    activeTab: next.activeTab,
    activeSiteSecurity: next.activeSiteSecurity,
    splitView: stableSplit,
    uncleanShutdown: next.uncleanShutdown,
    bootstrapError: next.bootstrapError,
    workspaceSummary: stableWorkspaceSummary,
    activeTabSummary: next.activeTabSummary,
    activeTabMeta: stableMeta,
    hostFaviconMap: next.hostFaviconMap,
    hibernatedWorkspaceCount,
    hibernatedTotalCount,
  };
  emitTabStore();
}

export function releaseTabSelectorStore(owner: symbol): void {
  if (tabStoreOwner !== owner) return;
  tabStoreOwner = null;
  tabState = createInitialTabSelectorState();
  emitTabStore();
}

export function resetTabSelectorStoreForTests(): void {
  tabStoreOwner = null;
  tabState = createInitialTabSelectorState();
  emitTabStore();
}

// ---------------------------------------------------------------------------
// External Store 2: Lightweight Overlay Selector Store
// ---------------------------------------------------------------------------

let overlayState: OverlaySelectorState = createInitialOverlaySelectorState();
let overlayStoreOwner: symbol | null = null;
const overlayListeners = new Set<() => void>();

function emitOverlayStore(): void {
  for (const listener of overlayListeners) {
    listener();
  }
}

export function subscribeOverlaySelectorStore(listener: () => void): () => void {
  overlayListeners.add(listener);
  return () => {
    overlayListeners.delete(listener);
  };
}

export function getOverlaySelectorSnapshot(): OverlaySelectorState {
  return overlayState;
}

export function syncOverlaySelectorStore(owner: symbol, next: OverlaySelectorState): void {
  overlayStoreOwner = owner;
  if (shallowEqual(overlayState, next)) {
    return;
  }
  overlayState = next;
  emitOverlayStore();
}

export function releaseOverlaySelectorStore(owner: symbol): void {
  if (overlayStoreOwner !== owner) return;
  overlayStoreOwner = null;
  overlayState = createInitialOverlaySelectorState();
  emitOverlayStore();
}

export function resetOverlaySelectorStoreForTests(): void {
  overlayStoreOwner = null;
  overlayState = createInitialOverlaySelectorState();
  emitOverlayStore();
}

// ---------------------------------------------------------------------------
// Internal Legacy Fallback State Builders (used only in tests without TabsProvider)
// ---------------------------------------------------------------------------

function buildFallbackTabState(
  list: TabsListContextValue | null,
  active: ActiveTabContextValue | null,
  core: TabsCoreContextValue | null,
  security: SiteSecurityContextValue | null
): TabSelectorState | null {
  if (!list && !core) return null;
  const tabs = list?.tabs ?? core?.tabs ?? EMPTY_TABS;
  const workspaceTabs = list?.workspaceTabs ?? core?.workspaceTabs ?? EMPTY_TABS;
  const visibleTabs = list?.visibleTabs ?? core?.visibleTabs ?? workspaceTabs;
  const essentialsTabs = list?.essentialsTabs ?? core?.essentialsTabs ?? EMPTY_TABS;
  const workspacePinnedTabs = list?.workspacePinnedTabs ?? core?.workspacePinnedTabs ?? EMPTY_TABS;
  const todayTabs = list?.todayTabs ?? core?.todayTabs ?? EMPTY_TABS;
  const tabGroups = list?.tabGroups ?? core?.tabGroups ?? EMPTY_GROUPS;
  const tabFolders = list?.tabFolders ?? core?.tabFolders ?? EMPTY_FOLDERS;
  const workspaces = list?.workspaces ?? core?.workspaces ?? DEFAULT_WORKSPACES;
  const activeWorkspaceId =
    list?.activeWorkspaceId ?? core?.activeWorkspaceId ?? DEFAULT_WORKSPACE_ID;
  const activeWorkspace = list?.activeWorkspace ?? core?.activeWorkspace ?? null;
  const lockedWorkspaceIds = list?.lockedWorkspaceIds ?? core?.lockedWorkspaceIds ?? EMPTY_STRINGS;
  const tabStripScope = list?.tabStripScope ?? core?.tabStripScope ?? 'workspace';
  const activeTabId = active?.activeTabId ?? core?.activeTabId ?? null;
  const activeTab = active?.activeTab ?? core?.activeTab ?? null;
  const activeSiteSecurity = security?.activeSiteSecurity ?? null;
  const splitView = list?.splitView ?? core?.splitView ?? DEFAULT_SPLIT_VIEW;
  const uncleanShutdown = list?.uncleanShutdown ?? core?.uncleanShutdown ?? false;
  const bootstrapError = list?.bootstrapError ?? core?.bootstrapError ?? null;

  return {
    ready: list?.ready ?? core?.ready ?? false,
    tabs,
    workspaceTabs,
    visibleTabs,
    essentialsTabs,
    workspacePinnedTabs,
    todayTabs,
    tabGroups,
    tabFolders,
    workspaces,
    activeWorkspaceId,
    activeWorkspace,
    lockedWorkspaceIds,
    tabStripScope,
    activeTabId,
    activeTab,
    activeSiteSecurity,
    splitView,
    uncleanShutdown,
    bootstrapError,
    workspaceSummary: {
      activeWorkspaceId,
      activeWorkspace,
      workspaces,
      lockedWorkspaceIds,
      tabStripScope,
    },
    activeTabSummary: buildActiveTabSummary(activeTab),
    activeTabMeta: buildActiveTabMeta(activeTab, activeSiteSecurity),
    hostFaviconMap: buildHostFaviconMap(tabs),
    hibernatedWorkspaceCount: countHibernated(workspaceTabs),
    hibernatedTotalCount: countHibernated(tabs),
  };
}

function buildFallbackOverlayState(
  legacy: OverlayContextValue | null,
  core: OverlayCoreContextValue | null
): OverlaySelectorState | null {
  const src = legacy ?? core;
  if (!src) return null;
  return {
    sidebarPanel: src.sidebarPanel,
    verticalTabsCollapsed: src.verticalTabsCollapsed,
    glassDrawerOpen: Boolean(src.glassDrawerOpen),
    activePopover: src.activePopover,
    commandPaletteOpen: src.commandPaletteOpen,
    findBarOpen: src.findBarOpen,
    clearDataModalOpen: src.clearDataModalOpen,
    zenMode: src.zenMode,
    visualSwitcherOpen: src.visualSwitcherOpen,
    qrModalOpen: src.qrModalOpen,
    regionCaptureOpen: src.regionCaptureOpen,
    readerContent: src.readerContent,
    tabContextMenu: src.tabContextMenu,
    hasOverlay: src.hasOverlay,
    isFullscreen: Boolean(src.isFullscreen),
    glance: src.glance ?? DEFAULT_GLANCE_STATE,
  };
}

type SelectorCache<S, T> =
  | { initialized: false }
  | {
      initialized: true;
      state: S;
      selector: (state: S) => T;
      value: T;
    };

// ---------------------------------------------------------------------------
// Public Reactive Selectors (`useSyncExternalStore`)
// ---------------------------------------------------------------------------

/**
 * Fine-grained reactive selector over tab/workspace/split-view state backed by `useSyncExternalStore`.
 * Components using this hook never subscribe to `TabsListContext` or `TabsCoreContext` in production,
 * eliminating root shell re-render cascades on background tab updates.
 */
export function useTabSelector<T>(
  selector: (state: TabSelectorState) => T,
  isEqual: (a: T, b: T) => boolean = Object.is
): T {
  const isBound = useContext(TabSelectorStoreContext);
  const cacheRef = useRef<SelectorCache<TabSelectorState, T>>({ initialized: false });
  const fallbackCacheRef = useRef<{ initialized: false } | { initialized: true; value: T }>({
    initialized: false,
  });

  const getSelectedSnapshot = (): T => {
    const current = getTabSelectorSnapshot();
    const cache = cacheRef.current;
    if (cache.initialized && cache.state === current && cache.selector === selector) {
      return cache.value;
    }
    const nextValue = selector(current);
    if (cache.initialized && isEqual(cache.value, nextValue)) {
      cacheRef.current = {
        initialized: true,
        state: current,
        selector,
        value: cache.value,
      };
      return cache.value;
    }
    cacheRef.current = {
      initialized: true,
      state: current,
      selector,
      value: nextValue,
    };
    return nextValue;
  };

  const storeValue = useSyncExternalStore(
    subscribeTabSelectorStore,
    getSelectedSnapshot,
    getSelectedSnapshot
  );

  if (isBound || !legacyFallbackContexts) {
    return storeValue;
  }

  const list = use(legacyFallbackContexts.TabsListContext);
  const active = use(legacyFallbackContexts.ActiveTabContext);
  const core = use(legacyFallbackContexts.TabsCoreContext);
  const security = use(legacyFallbackContexts.SiteSecurityContext);
  const fallbackState = buildFallbackTabState(list, active, core, security);
  if (!fallbackState) {
    return storeValue;
  }

  const nextFallbackValue = selector(fallbackState);
  const prevFallback = fallbackCacheRef.current;
  if (prevFallback.initialized && isEqual(prevFallback.value, nextFallbackValue)) {
    return prevFallback.value;
  }
  fallbackCacheRef.current = { initialized: true, value: nextFallbackValue };
  return nextFallbackValue;
}

const selectActiveTabId = (s: TabSelectorState): string | null => s.activeTabId;
const selectActiveTabMeta = (s: TabSelectorState): ActiveTabMeta | null => s.activeTabMeta;
const selectWorkspacesSummary = (s: TabSelectorState): WorkspaceSummary => s.workspaceSummary;
const selectSplitView = (s: TabSelectorState): SplitViewState => s.splitView;
const selectAllTabCount = (s: TabSelectorState): number => s.tabs.length;
const selectWorkspaceTabCount = (s: TabSelectorState): number => s.workspaceTabs.length;
const selectHibernatedWorkspaceCount = (s: TabSelectorState): number => s.hibernatedWorkspaceCount;
const selectHibernatedTotalCount = (s: TabSelectorState): number => s.hibernatedTotalCount;

/** Selects only the active tab ID; skips re-renders when tab metadata changes. */
export function useActiveTabIdSelector(): string | null {
  return useTabSelector(selectActiveTabId);
}

/**
 * Selects narrow metadata for the active tab (id, url, title, loading, canGoBack, canGoForward,
 * favicon, security, zoomFactor). Immune to background tab updates.
 */
export function useActiveTabMetaSelector(): ActiveTabMeta | null {
  return useTabSelector(selectActiveTabMeta, isActiveTabMetaEqual);
}

/**
 * Selects total tab count across the window, or tab count within a specific `workspaceId`.
 * Immune to tab title/loading/favicon updates.
 */
export function useTabCountSelector(workspaceId?: string): number {
  return useTabSelector((state) => {
    if (!workspaceId) return selectAllTabCount(state);
    let count = 0;
    for (let i = 0; i < state.tabs.length; i += 1) {
      if (state.tabs[i]?.workspaceId === workspaceId) count += 1;
    }
    return count;
  });
}

/** Selects the number of tabs in the currently active workspace. */
export function useWorkspaceTabCountSelector(): number {
  return useTabSelector(selectWorkspaceTabCount);
}

/** Selects workspace list & active workspace summary; immune to tab title/loading/favicon churn. */
export function useWorkspacesSelector(): WorkspaceSummary {
  return useTabSelector(selectWorkspacesSummary, isWorkspaceSummaryEqual);
}

/** Selects split-view layout state; immune to unrelated tab ticks. */
export function useSplitViewSelector(): SplitViewState {
  return useTabSelector(selectSplitView, areSplitViewsEqual);
}

/**
 * Selects the count of hibernated tabs (default `'workspace'` matching `VerticalTabBar`,
 * or `'all'` across all workspaces).
 */
export function useHibernatedCountSelector(scope: 'workspace' | 'all' = 'workspace'): number {
  return useTabSelector(
    scope === 'all' ? selectHibernatedTotalCount : selectHibernatedWorkspaceCount
  );
}

const identityOverlaySelector = (s: OverlaySelectorState): OverlaySelectorState => s;

/**
 * Fine-grained reactive selector over lightweight overlay state synced from `OverlayProvider`.
 * Pass a selector `(s) => s.activePopover` to subscribe only to that slice.
 */
export function useOverlaySelector(): OverlaySelectorState;
export function useOverlaySelector<T>(
  selector: (state: OverlaySelectorState) => T,
  isEqual?: (a: T, b: T) => boolean
): T;
export function useOverlaySelector<T = OverlaySelectorState>(
  selector?: (state: OverlaySelectorState) => T,
  isEqual: (a: T, b: T) => boolean = Object.is
): T {
  const isBound = useContext(OverlaySelectorStoreContext);
  const resolvedSelector = (selector ?? identityOverlaySelector) as (
    state: OverlaySelectorState
  ) => T;
  const cacheRef = useRef<SelectorCache<OverlaySelectorState, T>>({ initialized: false });
  const fallbackCacheRef = useRef<{ initialized: false } | { initialized: true; value: T }>({
    initialized: false,
  });

  const getSelectedSnapshot = (): T => {
    const current = getOverlaySelectorSnapshot();
    const cache = cacheRef.current;
    if (cache.initialized && cache.state === current && cache.selector === resolvedSelector) {
      return cache.value;
    }
    const nextValue = resolvedSelector(current);
    if (cache.initialized && isEqual(cache.value, nextValue)) {
      cacheRef.current = {
        initialized: true,
        state: current,
        selector: resolvedSelector,
        value: cache.value,
      };
      return cache.value;
    }
    cacheRef.current = {
      initialized: true,
      state: current,
      selector: resolvedSelector,
      value: nextValue,
    };
    return nextValue;
  };

  const storeValue = useSyncExternalStore(
    subscribeOverlaySelectorStore,
    getSelectedSnapshot,
    getSelectedSnapshot
  );

  if (isBound || !legacyFallbackContexts) {
    return storeValue;
  }

  const legacy = use(legacyFallbackContexts.OverlayContext);
  const core = use(legacyFallbackContexts.OverlayCoreContext);
  const fallbackState = buildFallbackOverlayState(legacy, core);
  if (!fallbackState) {
    return storeValue;
  }

  const nextFallbackValue = resolvedSelector(fallbackState);
  const prevFallback = fallbackCacheRef.current;
  if (prevFallback.initialized && isEqual(prevFallback.value, nextFallbackValue)) {
    return prevFallback.value;
  }
  fallbackCacheRef.current = { initialized: true, value: nextFallbackValue };
  return nextFallbackValue;
}
