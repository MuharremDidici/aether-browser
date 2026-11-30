import React, { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES, TAB_GROUP_COLORS } from '@shared/constants';
import type {
  Bookmark,
  BrowserSettings,
  DownloadItem,
  FindInPageResult,
  ReaderModeContent,
  SidebarPanel,
  SplitViewState,
  SystemMetrics,
  Tab,
  TabGroup,
  WindowState,
  Workspace,
} from '@shared/types';
import type { BlockedRequestEvent, ShieldStats, SiteSecurityInfo } from '@shared/security-types';
import {
  aetherExtras,
  compileBoostCss,
  getAetherAPI,
  type PageContextMenuPayload,
  type SiteBoostConfig,
  type TranslateStatePayload,
} from '../services/aetherClient';
import { applyThemeToDocument, getSavedAccentId, saveAccentId } from '../utils/theme';

export type ActivePopover =
  | 'none'
  | 'site-info'
  | 'shield'
  | 'eco'
  | 'workspace'
  | 'menu'
  | 'tab-search'
  | 'translate'
  | 'boost'
  | 'focus-timer';

export interface FocusTimerState {
  running: boolean;
  secondsLeft: number;
  presetMinutes: number;
}
export type ExtendedSidebarPanel = SidebarPanel | 'reading-list' | 'notes';
export type ToastTone = 'info' | 'success' | 'shield';

export interface ToastItem {
  id: number;
  message: string;
  tone: ToastTone;
}

export interface TabContextMenuState {
  tabId: string;
  x: number;
  y: number;
}

export interface BrowserContextValue {
  api: AetherAPI;
  ready: boolean;
  tabs: Tab[];
  workspaceTabs: Tab[];
  activeTabId: string | null;
  activeTab: Tab | null;
  tabGroups: TabGroup[];
  workspaces: Workspace[];
  activeWorkspaceId: string;
  activeWorkspace: Workspace | null;
  splitView: SplitViewState;
  settings: BrowserSettings;
  windowState: WindowState;
  shieldStats: ShieldStats;
  recentBlocked: BlockedRequestEvent[];
  activeSiteSecurity: SiteSecurityInfo | null;
  metrics: SystemMetrics | null;
  downloads: DownloadItem[];
  bookmarks: Bookmark[];
  findResult: FindInPageResult | null;

  // UI state
  sidebarPanel: ExtendedSidebarPanel;
  setSidebarPanel: (panel: ExtendedSidebarPanel) => void;
  toggleSidebarPanel: (panel: Exclude<ExtendedSidebarPanel, 'none'>) => void;
  verticalTabsCollapsed: boolean;
  setVerticalTabsCollapsed: (collapsed: boolean) => void;
  activePopover: ActivePopover;
  setActivePopover: (popover: ActivePopover) => void;
  omniboxDropdownOpen: boolean;
  setOmniboxDropdownOpen: (open: boolean) => void;
  omniboxFocusTrigger: number;
  focusOmnibox: () => void;
  commandPaletteOpen: boolean;
  setCommandPaletteOpen: (open: boolean) => void;
  findBarOpen: boolean;
  setFindBarOpen: (open: boolean) => void;
  clearDataModalOpen: boolean;
  setClearDataModalOpen: (open: boolean) => void;
  zenMode: boolean;
  setZenMode: (zen: boolean) => void;
  visualSwitcherOpen: boolean;
  setVisualSwitcherOpen: (open: boolean) => void;
  qrModalOpen: boolean;
  setQrModalOpen: (open: boolean) => void;
  boosts: Record<string, SiteBoostConfig>;
  updateSiteBoost: (origin: string, config: SiteBoostConfig) => Promise<void>;
  resetSiteBoost: (origin: string) => Promise<void>;
  focusTimer: FocusTimerState;
  toggleFocusTimer: () => void;
  resetFocusTimer: () => void;
  setFocusTimerPreset: (minutes: number) => void;
  statusBarText: string;
  overlayBackdropUrl: string | null;
  readerContent: ReaderModeContent | null;
  setReaderContent: (content: ReaderModeContent | null) => void;
  toggleReaderMode: () => Promise<void>;
  tabContextMenu: TabContextMenuState | null;
  setTabContextMenu: (menu: TabContextMenuState | null) => void;
  pageContextMenu: PageContextMenuPayload | null;
  setPageContextMenu: (menu: PageContextMenuPayload | null) => void;
  translateStates: Record<string, TranslateStatePayload>;
  modalOverlayOpen: boolean;
  setModalOverlayOpen: (open: boolean) => void;
  accentId: string;
  setAccentId: (id: string) => void;
  toasts: ToastItem[];
  showToast: (msg: string, tone?: ToastTone) => void;
  dismissToast: (id: number) => void;

  // Helpers
  refreshBookmarks: () => Promise<void>;
  refreshSiteSecurity: () => Promise<void>;
  openInternalPage: (page: string) => Promise<void>;
  closeAllOverlays: () => void;
}

const DEFAULT_SHIELD_STATS: ShieldStats = {
  totalBlocked: 0,
  adBlockCount: 0,
  trackerBlockCount: 0,
  cryptominerBlockCount: 0,
  malwareBlockCount: 0,
  httpsUpgrades: 0,
  trackingParamsStripped: 0,
  estimatedBytesSaved: 0,
  estimatedTimeSavedMs: 0,
  perTabBlocked: {},
};

const BrowserContext = createContext<BrowserContextValue | null>(null);

export const BrowserProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const api = useMemo(() => getAetherAPI(), []);

  const [ready, setReady] = useState(false);
  const [tabs, setTabs] = useState<Tab[]>([]);
  const [activeTabId, setActiveTabId] = useState<string | null>(null);
  const [tabGroups, setTabGroups] = useState<TabGroup[]>([]);
  const [workspaces, setWorkspaces] = useState<Workspace[]>(DEFAULT_WORKSPACES);
  const [activeWorkspaceId, setActiveWorkspaceId] = useState<string>(DEFAULT_WORKSPACES[0].id);
  const [splitView, setSplitView] = useState<SplitViewState>({
    enabled: false,
    leftTabId: null,
    rightTabId: null,
    activePane: 'left',
    ratio: 0.5,
  });
  const [settings, setSettings] = useState<BrowserSettings>(DEFAULT_SETTINGS);
  const [windowState, setWindowState] = useState<WindowState>({
    isMaximized: false,
    isFullScreen: false,
    isFocused: true,
    width: 1280,
    height: 800,
  });
  const [shieldStats, setShieldStats] = useState<ShieldStats>(DEFAULT_SHIELD_STATS);
  const [recentBlocked, setRecentBlocked] = useState<BlockedRequestEvent[]>([]);
  const [activeSiteSecurity, setActiveSiteSecurity] = useState<SiteSecurityInfo | null>(null);
  const [metrics, setMetrics] = useState<SystemMetrics | null>(null);
  const [downloads, setDownloads] = useState<DownloadItem[]>([]);
  const [bookmarks, setBookmarks] = useState<Bookmark[]>([]);
  const [findResult, setFindResult] = useState<FindInPageResult | null>(null);

  // UI state
  const [sidebarPanel, setSidebarPanel] = useState<ExtendedSidebarPanel>('none');
  const [verticalTabsCollapsed, setVerticalTabsCollapsed] = useState(false);
  const [activePopover, setActivePopover] = useState<ActivePopover>('none');
  const [omniboxDropdownOpen, setOmniboxDropdownOpen] = useState(false);
  const [omniboxFocusTrigger, setOmniboxFocusTrigger] = useState(0);
  const [commandPaletteOpen, setCommandPaletteOpen] = useState(false);
  const [findBarOpen, setFindBarOpen] = useState(false);
  const [clearDataModalOpen, setClearDataModalOpen] = useState(false);
  const [zenMode, setZenMode] = useState(false);
  const [visualSwitcherOpen, setVisualSwitcherOpen] = useState(false);
  const [qrModalOpen, setQrModalOpen] = useState(false);
  const [boosts, setBoosts] = useState<Record<string, SiteBoostConfig>>({});
  const [focusTimer, setFocusTimer] = useState<FocusTimerState>({
    running: false,
    secondsLeft: 25 * 60,
    presetMinutes: 25,
  });
  const [statusBarText, setStatusBarText] = useState('');
  const [overlayBackdropUrl, setOverlayBackdropUrl] = useState<string | null>(null);
  const [readerContent, setReaderContent] = useState<ReaderModeContent | null>(null);
  const [tabContextMenu, setTabContextMenu] = useState<TabContextMenuState | null>(null);
  const [pageContextMenu, setPageContextMenu] = useState<PageContextMenuPayload | null>(null);
  const [translateStates, setTranslateStates] = useState<Record<string, TranslateStatePayload>>({});
  const [modalOverlayOpen, setModalOverlayOpen] = useState(false);
  const [accentId, setAccentIdState] = useState<string>(() => getSavedAccentId());
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const toastSeqRef = useRef(0);

  const dismissToast = useCallback((id: number) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const showToast = useCallback((msg: string, tone: ToastTone = 'info') => {
    const id = ++toastSeqRef.current;
    setToasts((prev) => [...prev.slice(-2), { id, message: msg, tone }]);
    window.setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, 2200);
  }, []);

  const setAccentId = useCallback((id: string) => {
    setAccentIdState(id);
    saveAccentId(id);
  }, []);

  const refreshBookmarks = useCallback(async () => {
    try {
      const list = await api.bookmarks.list();
      setBookmarks(list);
    } catch {
      // ignore
    }
  }, [api]);

  const activeTab = useMemo(
    () => tabs.find((t) => t.id === activeTabId) ?? null,
    [tabs, activeTabId]
  );

  const workspaceTabs = useMemo(
    () => tabs.filter((t) => t.workspaceId === activeWorkspaceId),
    [tabs, activeWorkspaceId]
  );

  const activeWorkspace = useMemo(
    () => workspaces.find((w) => w.id === activeWorkspaceId) ?? null,
    [workspaces, activeWorkspaceId]
  );

  const refreshSiteSecurity = useCallback(async () => {
    if (!activeTab) {
      setActiveSiteSecurity(null);
      return;
    }
    try {
      const info = await api.security.getSiteInfo(activeTab.url, activeTab.id);
      setActiveSiteSecurity(info);
    } catch {
      // ignore
    }
  }, [api, activeTab]);

  // Initial bootstrap & IPC event subscriptions
  useEffect(() => {
    let mounted = true;

    async function bootstrap() {
      try {
        const [snapshot, bms, dls, met] = await Promise.all([
          api.app.getSnapshot(),
          api.bookmarks.list().catch(() => [] as Bookmark[]),
          api.downloads.list().catch(() => [] as DownloadItem[]),
          api.performance.getMetrics().catch(() => null),
        ]);
        if (!mounted) return;
        setTabs(snapshot.tabs);
        setActiveTabId(snapshot.activeTabId);
        setTabGroups(snapshot.tabGroups);
        setWorkspaces(snapshot.workspaces);
        setActiveWorkspaceId(snapshot.activeWorkspaceId);
        setSplitView(snapshot.splitView);
        setSettings(snapshot.settings);
        setWindowState(snapshot.windowState);
        setShieldStats(snapshot.shieldStats);
        if (snapshot.activeSiteSecurity) setActiveSiteSecurity(snapshot.activeSiteSecurity);
        setBookmarks(bms);
        setDownloads(dls);
        if (met) setMetrics(met);
        aetherExtras.listBoosts().then(setBoosts).catch(() => {});
      } finally {
        if (mounted) setReady(true);
      }
    }

    bootstrap();

    const unsubs = [
      api.on.tabsUpdated((payload) => {
        setTabs(payload.tabs);
        setActiveTabId(payload.activeTabId);
      }),
      api.on.groupsUpdated((groups) => setTabGroups(groups)),
      api.on.workspacesUpdated((payload) => {
        setWorkspaces(payload.workspaces);
        setActiveWorkspaceId(payload.activeWorkspaceId);
      }),
      api.on.splitViewUpdated((state) => setSplitView(state)),
      api.on.windowStateUpdated((state) => setWindowState(state)),
      api.on.settingsUpdated((s) => setSettings(s)),
      api.on.metricsUpdated((m) => setMetrics(m)),
      api.on.downloadsUpdated((d) => setDownloads(d)),
      api.on.shieldStatsUpdated((s) => setShieldStats(s)),
      api.on.shieldBlockedRequest((ev) => {
        setRecentBlocked((prev) => [ev, ...prev].slice(0, 12));
        setShieldStats((prev) => ({
          ...prev,
          totalBlocked: prev.totalBlocked + 1,
          adBlockCount: prev.adBlockCount + (ev.category === 'ad' ? 1 : 0),
          trackerBlockCount: prev.trackerBlockCount + (ev.category === 'tracker' ? 1 : 0),
          cryptominerBlockCount: prev.cryptominerBlockCount + (ev.category === 'cryptominer' ? 1 : 0),
          malwareBlockCount: prev.malwareBlockCount + (ev.category === 'malware' ? 1 : 0),
        }));
      }),
      api.on.findInPageResult((r) => setFindResult(r)),
      aetherExtras.onStatusBarText((payload) => setStatusBarText(payload?.text ?? '')),
      aetherExtras.onOverlayBackdrop((payload) => setOverlayBackdropUrl(payload?.dataUrl ?? null)),
      aetherExtras.onTranslateState((payload) => {
        if (!payload?.tabId) return;
        setTranslateStates((prev) => ({ ...prev, [payload.tabId]: payload }));
      }),
      aetherExtras.onPageContextMenu((payload) => {
        if (!payload) return;
        setActivePopover('none');
        setTabContextMenu(null);
        setPageContextMenu(payload);
      }),
    ];

    return () => {
      mounted = false;
      unsubs.forEach((u) => u());
    };
  }, [api]);

  // Apply theme & accent whenever theme, accent, or eco mode changes
  useEffect(() => {
    const ecoReduced = settings.eco.mode === 'ultra-eco';
    applyThemeToDocument(settings.theme, accentId, ecoReduced);
  }, [settings.theme, settings.eco.mode, accentId]);

  // Apply subtle workspace tint to the Unified Atmospheric Frame
  useEffect(() => {
    const colorKey = activeWorkspace?.color ?? 'indigo';
    const hex = TAB_GROUP_COLORS[colorKey]?.hex ?? '#6366f1';
    const r = parseInt(hex.slice(1, 3), 16);
    const g = parseInt(hex.slice(3, 5), 16);
    const b = parseInt(hex.slice(5, 7), 16);
    document.documentElement.style.setProperty(
      '--aether-workspace-tint',
      `rgba(${r}, ${g}, ${b}, 0.09)`
    );
  }, [activeWorkspace?.color]);

  // Focus timer tick (ONLY runs when active — 0% CPU when paused/idle)
  useEffect(() => {
    if (!focusTimer.running) return;
    const id = window.setInterval(() => {
      setFocusTimer((prev) => {
        if (!prev.running) return prev;
        if (prev.secondsLeft <= 1) {
          showToast('Focus session complete!', 'success');
          return { ...prev, running: false, secondsLeft: 0 };
        }
        return { ...prev, secondsLeft: prev.secondsLeft - 1 };
      });
    }, 1000);
    return () => window.clearInterval(id);
  }, [focusTimer.running, showToast]);

  const toggleFocusTimer = useCallback(() => {
    setFocusTimer((prev) => ({
      ...prev,
      secondsLeft: prev.secondsLeft === 0 ? prev.presetMinutes * 60 : prev.secondsLeft,
      running: !prev.running,
    }));
  }, []);

  const resetFocusTimer = useCallback(() => {
    setFocusTimer((prev) => ({
      ...prev,
      running: false,
      secondsLeft: prev.presetMinutes * 60,
    }));
  }, []);

  const setFocusTimerPreset = useCallback((minutes: number) => {
    setFocusTimer({ running: false, presetMinutes: minutes, secondsLeft: minutes * 60 });
  }, []);

  const updateSiteBoost = useCallback(
    async (origin: string, config: SiteBoostConfig) => {
      setBoosts((prev) => ({ ...prev, [origin]: config }));
      await aetherExtras.saveBoost(origin, config);
      if (activeTabId) {
        await aetherExtras.applyBoost(activeTabId, compileBoostCss(config));
      }
    },
    [activeTabId]
  );

  const resetSiteBoost = useCallback(
    async (origin: string) => {
      setBoosts((prev) => {
        const next = { ...prev };
        delete next[origin];
        return next;
      });
      await aetherExtras.deleteBoost(origin);
      if (activeTabId) {
        await aetherExtras.applyBoost(activeTabId, '');
      }
    },
    [activeTabId]
  );

  // Refresh site security info when active tab URL changes
  useEffect(() => {
    refreshSiteSecurity();
  }, [activeTab?.id, activeTab?.url, activeTab?.blockedCount, refreshSiteSecurity]);

  // Notify native host whenever any overlay needs to render above WebContentsView / WebView2
  // Note: findBarOpen is now rendered inline in the top chrome bar so live WebView2 stays visible!
  const hasOverlay =
    activePopover !== 'none' ||
    omniboxDropdownOpen ||
    commandPaletteOpen ||
    readerContent !== null ||
    tabContextMenu !== null ||
    pageContextMenu !== null ||
    modalOverlayOpen ||
    clearDataModalOpen ||
    visualSwitcherOpen ||
    qrModalOpen;

  useEffect(() => {
    api.window.setOverlayVisible(hasOverlay).catch(() => {});
  }, [api, hasOverlay]);

  const toggleSidebarPanel = useCallback((panel: Exclude<ExtendedSidebarPanel, 'none'>) => {
    setSidebarPanel((prev) => (prev === panel ? 'none' : panel));
  }, []);

  const focusOmnibox = useCallback(() => {
    setOmniboxFocusTrigger((n) => n + 1);
  }, []);

  const closeAllOverlays = useCallback(() => {
    setActivePopover('none');
    setOmniboxDropdownOpen(false);
    setCommandPaletteOpen(false);
    setTabContextMenu(null);
    setPageContextMenu(null);
    setReaderContent(null);
    setClearDataModalOpen(false);
    setVisualSwitcherOpen(false);
    setQrModalOpen(false);
    if (findBarOpen) {
      setFindBarOpen(false);
      if (activeTabId) api.tabs.stopFind(activeTabId).catch(() => {});
    }
  }, [api, activeTabId, findBarOpen]);

  const toggleReaderMode = useCallback(async () => {
    if (readerContent) {
      setReaderContent(null);
      return;
    }
    if (!activeTab || activeTab.url.startsWith('aether://')) {
      showToast('Reader Mode is available on web articles');
      return;
    }
    try {
      const content = await api.tabs.getReaderContent(activeTab.id);
      if (content) {
        setReaderContent(content);
      } else {
        showToast('Could not extract readable article from this page');
      }
    } catch {
      showToast('Reader Mode unavailable for this page');
    }
  }, [api, activeTab, readerContent, showToast]);

  const openInternalPage = useCallback(
    async (page: string) => {
      const targetUrl = page.startsWith('aether://') ? page : `aether://${page}`;
      const existing = workspaceTabs.find((t) => t.url === targetUrl);
      if (existing) {
        await api.tabs.activate(existing.id);
      } else {
        await api.tabs.create({ url: targetUrl, activate: true });
      }
      setActivePopover('none');
      setCommandPaletteOpen(false);
    },
    [api, workspaceTabs]
  );

  const value = useMemo<BrowserContextValue>(
    () => ({
      api,
      ready,
      tabs,
      workspaceTabs,
      activeTabId,
      activeTab,
      tabGroups,
      workspaces,
      activeWorkspaceId,
      activeWorkspace,
      splitView,
      settings,
      windowState,
      shieldStats,
      recentBlocked,
      activeSiteSecurity,
      metrics,
      downloads,
      bookmarks,
      findResult,
      sidebarPanel,
      setSidebarPanel,
      toggleSidebarPanel,
      verticalTabsCollapsed,
      setVerticalTabsCollapsed,
      activePopover,
      setActivePopover,
      omniboxDropdownOpen,
      setOmniboxDropdownOpen,
      omniboxFocusTrigger,
      focusOmnibox,
      commandPaletteOpen,
      setCommandPaletteOpen,
      findBarOpen,
      setFindBarOpen,
      clearDataModalOpen,
      setClearDataModalOpen,
      zenMode,
      setZenMode,
      visualSwitcherOpen,
      setVisualSwitcherOpen,
      qrModalOpen,
      setQrModalOpen,
      boosts,
      updateSiteBoost,
      resetSiteBoost,
      focusTimer,
      toggleFocusTimer,
      resetFocusTimer,
      setFocusTimerPreset,
      statusBarText,
      overlayBackdropUrl,
      readerContent,
      setReaderContent,
      toggleReaderMode,
      tabContextMenu,
      setTabContextMenu,
      pageContextMenu,
      setPageContextMenu,
      translateStates,
      modalOverlayOpen,
      setModalOverlayOpen,
      accentId,
      setAccentId,
      toasts,
      showToast,
      dismissToast,
      refreshBookmarks,
      refreshSiteSecurity,
      openInternalPage,
      closeAllOverlays,
    }),
    [
      api,
      ready,
      tabs,
      workspaceTabs,
      activeTabId,
      activeTab,
      tabGroups,
      workspaces,
      activeWorkspaceId,
      activeWorkspace,
      splitView,
      settings,
      windowState,
      shieldStats,
      recentBlocked,
      activeSiteSecurity,
      metrics,
      downloads,
      bookmarks,
      findResult,
      sidebarPanel,
      toggleSidebarPanel,
      verticalTabsCollapsed,
      activePopover,
      omniboxDropdownOpen,
      omniboxFocusTrigger,
      focusOmnibox,
      commandPaletteOpen,
      findBarOpen,
      clearDataModalOpen,
      zenMode,
      visualSwitcherOpen,
      qrModalOpen,
      boosts,
      updateSiteBoost,
      resetSiteBoost,
      focusTimer,
      toggleFocusTimer,
      resetFocusTimer,
      setFocusTimerPreset,
      statusBarText,
      overlayBackdropUrl,
      readerContent,
      toggleReaderMode,
      tabContextMenu,
      pageContextMenu,
      translateStates,
      modalOverlayOpen,
      accentId,
      setAccentId,
      toasts,
      showToast,
      dismissToast,
      refreshBookmarks,
      refreshSiteSecurity,
      openInternalPage,
      closeAllOverlays,
    ]
  );

  return <BrowserContext.Provider value={value}>{children}</BrowserContext.Provider>;
};

export function useBrowser(): BrowserContextValue {
  const ctx = useContext(BrowserContext);
  if (!ctx) throw new Error('useBrowser must be used inside BrowserProvider');
  return ctx;
}
