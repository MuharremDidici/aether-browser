import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import type { AetherAPI } from '@shared/ipc';
import { APP_VERSION, DEFAULT_SETTINGS, DEFAULT_WORKSPACES, TAB_GROUP_COLORS } from '@shared/constants';
import type {
  AppUpdateState,
  Bookmark,
  BrowserSettings,
  DownloadItem,
  FindInPageResult,
  ReaderModeContent,
  SidebarPanel,
  SiteBoostConfig,
  SplitViewState,
  SystemMetrics,
  Tab,
  TabGroup,
  TranslateStatePayload,
  WindowState,
  Workspace,
} from '@shared/types';
import type {
  BlockedRequestEvent,
  ForgetfulDomainToggleResult,
  PermissionDecision,
  PermissionPromptPayload,
  ShieldStats,
  SiteSecurityInfo,
  VaultAutofillStatePayload,
  VaultPasswordPromptPayload,
} from '@shared/security-types';
import {
  compileBoostCss,
  getAetherAPI,
  normalizeBoostConfig,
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
  | 'focus-timer'
  | 'media'
  | 'screenshot'
  | 'password';

export interface FocusTimerState {
  running: boolean;
  secondsLeft: number;
  presetMinutes: number;
}

export type ExtendedSidebarPanel = SidebarPanel | 'reading-list' | 'notes' | 'ai';
export type ToastTone = 'info' | 'success' | 'shield' | 'error';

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

const DEFAULT_SHIELD_STATS: ShieldStats = {
  totalBlocked: 0,
  adBlockCount: 0,
  trackerBlockCount: 0,
  cryptominerBlockCount: 0,
  malwareBlockCount: 0,
  httpsUpgrades: 0,
  trackingParamsStripped: 0,
  popupsBlocked: 0,
  cookieBannersBlocked: 0,
  estimatedBytesSaved: 0,
  estimatedTimeSavedMs: 0,
  perTabBlocked: {},
};

// ---------------------------------------------------------------------------
// 1. Settings Context (low-frequency: theme, settings, accent, site boosts)
// ---------------------------------------------------------------------------

export interface SettingsContextValue {
  api: AetherAPI;
  settings: BrowserSettings;
  accentId: string;
  setAccentId: (id: string) => void;
  boosts: Record<string, SiteBoostConfig>;
  updateSiteBoost: (origin: string, config: SiteBoostConfig, tabId?: string | null) => Promise<void>;
  resetSiteBoost: (origin: string, tabId?: string | null) => Promise<void>;
}

interface SettingsInternalDispatch {
  setSettings: React.Dispatch<React.SetStateAction<BrowserSettings>>;
  setBoosts: React.Dispatch<React.SetStateAction<Record<string, SiteBoostConfig>>>;
}

const SettingsContext = createContext<SettingsContextValue | null>(null);
const SettingsDispatchContext = createContext<SettingsInternalDispatch | null>(null);

// ---------------------------------------------------------------------------
// 2. Split Telemetry Contexts (metrics, shieldStats, statusBar, timer, toasts)
// ---------------------------------------------------------------------------

export interface MetricsContextValue {
  metrics: SystemMetrics | null;
}

export interface ShieldStatsContextValue {
  shieldStats: ShieldStats;
  recentBlocked: BlockedRequestEvent[];
}

export interface ToastActionsContextValue {
  showToast: (msg: string, tone?: ToastTone) => void;
  dismissToast: (id: number) => void;
}

export interface ToastListContextValue {
  toasts: ToastItem[];
}

export interface FocusTimerContextValue {
  focusTimer: FocusTimerState;
  toggleFocusTimer: () => void;
  resetFocusTimer: () => void;
  setFocusTimerPreset: (minutes: number) => void;
}

export interface StatusBarContextValue {
  statusBarText: string;
}

export interface TelemetryContextValue
  extends MetricsContextValue,
    ShieldStatsContextValue,
    StatusBarContextValue,
    FocusTimerContextValue,
    ToastListContextValue,
    ToastActionsContextValue {}

interface TelemetryInternalDispatch {
  setMetrics: React.Dispatch<React.SetStateAction<SystemMetrics | null>>;
  setShieldStats: React.Dispatch<React.SetStateAction<ShieldStats>>;
  showToast: (msg: string, tone?: ToastTone) => void;
}

const MetricsContext = createContext<MetricsContextValue | null>(null);
const ShieldStatsContext = createContext<ShieldStatsContextValue | null>(null);
const ToastActionsContext = createContext<ToastActionsContextValue | null>(null);
const ToastListContext = createContext<ToastListContextValue | null>(null);
const FocusTimerContext = createContext<FocusTimerContextValue | null>(null);
const StatusBarContext = createContext<StatusBarContextValue | null>(null);
const TelemetryDispatchContext = createContext<TelemetryInternalDispatch | null>(null);

// ---------------------------------------------------------------------------
// 3. Overlay Context (UI popovers, modals, ref-counted WebView2 overlay stack)
// ---------------------------------------------------------------------------

export interface OverlayContextValue {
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
  readerContent: ReaderModeContent | null;
  setReaderContent: (content: ReaderModeContent | null) => void;
  tabContextMenu: TabContextMenuState | null;
  setTabContextMenu: (menu: TabContextMenuState | null) => void;
  modalOverlayCount: number;
  modalOverlayOpen: boolean;
  pushModalOverlay: () => void;
  popModalOverlay: () => void;
  setModalOverlayOpen: (open: boolean) => void;
  hasOverlay: boolean;
  passwordPrompt: VaultPasswordPromptPayload | null;
  setPasswordPrompt: (prompt: VaultPasswordPromptPayload | null) => void;
  autofillState: VaultAutofillStatePayload | null;
  setAutofillState: (state: VaultAutofillStatePayload | null) => void;
  closeAllOverlays: (activeTabId?: string | null) => void;
}

interface OverlayInternalDispatch {
  setActivePopover: React.Dispatch<React.SetStateAction<ActivePopover>>;
  setCommandPaletteOpen: React.Dispatch<React.SetStateAction<boolean>>;
  setReaderContent: React.Dispatch<React.SetStateAction<ReaderModeContent | null>>;
  setAutofillState: React.Dispatch<React.SetStateAction<VaultAutofillStatePayload | null>>;
  readerContentRef: React.RefObject<ReaderModeContent | null>;
}

const OverlayContext = createContext<OverlayContextValue | null>(null);
const OverlayDispatchContext = createContext<OverlayInternalDispatch | null>(null);

// ---------------------------------------------------------------------------
// 4. Tabs Context (tabs, groups, workspaces, splitView, bookmarks, downloads, security)
// ---------------------------------------------------------------------------

export interface TabsContextValue {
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
  windowState: WindowState;
  activeSiteSecurity: SiteSecurityInfo | null;
  downloads: DownloadItem[];
  bookmarks: Bookmark[];
  findResult: FindInPageResult | null;
  translateStates: Record<string, TranslateStatePayload>;
  uncleanShutdown: boolean;
  dismissCrashBanner: () => void;
  refreshBookmarks: () => Promise<void>;
  refreshSiteSecurity: () => Promise<void>;
  openInternalPage: (page: string) => Promise<void>;
  toggleReaderMode: () => Promise<void>;
  closeTabsToRight: (tabId: string) => Promise<number>;
}

const TabsContext = createContext<TabsContextValue | null>(null);

// ---------------------------------------------------------------------------
// 5. Permission Prompt & Forgetful Domain Context (isolated: zero unrelated re-renders)
// ---------------------------------------------------------------------------

export interface PermissionPromptContextValue {
  currentPrompt: PermissionPromptPayload | null;
  pendingCount: number;
  respondPermissionPrompt: (decision: PermissionDecision, remember?: boolean) => Promise<void>;
  dismissPermissionPrompt: () => void;
  toggleForgetfulDomain: (domain: string) => Promise<ForgetfulDomainToggleResult>;
}

export const PermissionPromptContext = createContext<PermissionPromptContextValue | null>(null);

// ---------------------------------------------------------------------------
// 6. App Auto-Updater Context (isolated: zero unrelated re-renders)
// ---------------------------------------------------------------------------

export interface AppUpdateContextValue {
  updateState: AppUpdateState;
  bannerDismissed: boolean;
  dismissBanner: () => void;
  checkForUpdates: () => Promise<AppUpdateState | null>;
  downloadUpdate: () => Promise<AppUpdateState | null>;
  installAndRestart: () => Promise<boolean>;
}

const DEFAULT_APP_UPDATE_STATE: AppUpdateState = {
  status: 'idle',
  currentVersion: APP_VERSION,
  downloadedBytes: 0,
  totalBytes: 0,
  percent: 0,
  sha256Verified: false,
};

const AppUpdateContext = createContext<AppUpdateContextValue | null>(null);

// ---------------------------------------------------------------------------
// Providers
// ---------------------------------------------------------------------------

const SettingsProvider: React.FC<{ api: AetherAPI; children: React.ReactNode }> = ({
  api,
  children,
}) => {
  const [settings, setSettings] = useState<BrowserSettings>(DEFAULT_SETTINGS);
  const [accentId, setAccentIdState] = useState<string>(() => getSavedAccentId());
  const [boosts, setBoosts] = useState<Record<string, SiteBoostConfig>>({});

  const setAccentId = useCallback((id: string) => {
    setAccentIdState(id);
    saveAccentId(id);
  }, []);

  useEffect(() => {
    return api.on.settingsUpdated((next) => setSettings(next));
  }, [api]);

  useEffect(() => {
    const ecoReduced = settings.eco.mode === 'eco' || settings.eco.mode === 'ultra-eco';
    applyThemeToDocument(settings.theme, accentId, ecoReduced);
  }, [settings.theme, settings.eco.mode, accentId]);

  const updateSiteBoost = useCallback(
    async (origin: string, config: SiteBoostConfig, tabId?: string | null) => {
      const normalized = normalizeBoostConfig(origin, config);
      setBoosts((prev) => ({ ...prev, [origin]: normalized }));
      await api.boosts.save(origin, normalized);
      if (tabId) {
        await api.boosts.apply(tabId, compileBoostCss(normalized));
      }
    },
    [api]
  );

  const resetSiteBoost = useCallback(
    async (origin: string, tabId?: string | null) => {
      setBoosts((prev) => {
        const next = { ...prev };
        delete next[origin];
        return next;
      });
      await api.boosts.delete(origin);
      if (tabId) {
        await api.boosts.apply(tabId, '');
      }
    },
    [api]
  );

  const dispatch = useMemo<SettingsInternalDispatch>(
    () => ({ setSettings, setBoosts }),
    []
  );

  const value = useMemo<SettingsContextValue>(
    () => ({
      api,
      settings,
      accentId,
      setAccentId,
      boosts,
      updateSiteBoost,
      resetSiteBoost,
    }),
    [api, settings, accentId, setAccentId, boosts, updateSiteBoost, resetSiteBoost]
  );

  return (
    <SettingsDispatchContext.Provider value={dispatch}>
      <SettingsContext.Provider value={value}>{children}</SettingsContext.Provider>
    </SettingsDispatchContext.Provider>
  );
};

const TelemetryProvider: React.FC<{ api: AetherAPI; children: React.ReactNode }> = ({
  api,
  children,
}) => {
  const [metrics, setMetrics] = useState<SystemMetrics | null>(null);
  const [shieldStats, setShieldStats] = useState<ShieldStats>(DEFAULT_SHIELD_STATS);
  const [recentBlocked, setRecentBlocked] = useState<BlockedRequestEvent[]>([]);
  const [statusBarText, setStatusBarText] = useState('');
  const [focusTimer, setFocusTimer] = useState<FocusTimerState>({
    running: false,
    secondsLeft: 25 * 60,
    presetMinutes: 25,
  });
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const toastSeqRef = useRef(0);

  const dismissToast = useCallback((id: number) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const showToast = useCallback((msg: string, tone: ToastTone = 'info') => {
    const id = ++toastSeqRef.current;
    setToasts((prev) => [...prev.slice(-2), { id, message: msg, tone }]);
    setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, 2200);
  }, []);

  useEffect(() => {
    const unsubs = [
      api.on.metricsUpdated((m) => setMetrics(m)),
      api.on.shieldStatsUpdated((s) => setShieldStats(s)),
      api.on.shieldBlockedRequest((ev) => {
        setRecentBlocked((prev) => [ev, ...prev].slice(0, 20));
        setShieldStats((prev) => ({
          ...prev,
          totalBlocked: prev.totalBlocked + 1,
          adBlockCount: prev.adBlockCount + (ev.category === 'ad' ? 1 : 0),
          trackerBlockCount: prev.trackerBlockCount + (ev.category === 'tracker' ? 1 : 0),
          cryptominerBlockCount:
            prev.cryptominerBlockCount + (ev.category === 'cryptominer' ? 1 : 0),
          malwareBlockCount: prev.malwareBlockCount + (ev.category === 'malware' ? 1 : 0),
        }));
      }),
      api.on.statusBarText((payload) => setStatusBarText(payload?.text ?? '')),
    ];
    return () => unsubs.forEach((u) => u());
  }, [api]);

  // Focus timer tick (ONLY runs when active — 0% CPU when paused/idle)
  useEffect(() => {
    if (!focusTimer.running) return;
    const id = setInterval(() => {
      setFocusTimer((prev) => {
        if (!prev.running) return prev;
        if (prev.secondsLeft <= 1) {
          showToast('Focus session complete!', 'success');
          return { ...prev, running: false, secondsLeft: 0 };
        }
        return { ...prev, secondsLeft: prev.secondsLeft - 1 };
      });
    }, 1000);
    return () => clearInterval(id);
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

  const dispatch = useMemo<TelemetryInternalDispatch>(
    () => ({ setMetrics, setShieldStats, showToast }),
    [showToast]
  );

  const metricsValue = useMemo<MetricsContextValue>(() => ({ metrics }), [metrics]);
  const shieldStatsValue = useMemo<ShieldStatsContextValue>(
    () => ({ shieldStats, recentBlocked }),
    [shieldStats, recentBlocked]
  );
  const toastActionsValue = useMemo<ToastActionsContextValue>(
    () => ({ showToast, dismissToast }),
    [showToast, dismissToast]
  );
  const toastListValue = useMemo<ToastListContextValue>(() => ({ toasts }), [toasts]);
  const focusTimerValue = useMemo<FocusTimerContextValue>(
    () => ({ focusTimer, toggleFocusTimer, resetFocusTimer, setFocusTimerPreset }),
    [focusTimer, toggleFocusTimer, resetFocusTimer, setFocusTimerPreset]
  );
  const statusBarValue = useMemo<StatusBarContextValue>(
    () => ({ statusBarText }),
    [statusBarText]
  );

  return (
    <TelemetryDispatchContext.Provider value={dispatch}>
      <ToastActionsContext.Provider value={toastActionsValue}>
        <ToastListContext.Provider value={toastListValue}>
          <StatusBarContext.Provider value={statusBarValue}>
            <FocusTimerContext.Provider value={focusTimerValue}>
              <MetricsContext.Provider value={metricsValue}>
                <ShieldStatsContext.Provider value={shieldStatsValue}>
                  {children}
                </ShieldStatsContext.Provider>
              </MetricsContext.Provider>
            </FocusTimerContext.Provider>
          </StatusBarContext.Provider>
        </ToastListContext.Provider>
      </ToastActionsContext.Provider>
    </TelemetryDispatchContext.Provider>
  );
};

const OverlayProvider: React.FC<{ api: AetherAPI; children: React.ReactNode }> = ({
  api,
  children,
}) => {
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
  const [readerContent, setReaderContent] = useState<ReaderModeContent | null>(null);
  const [tabContextMenu, setTabContextMenu] = useState<TabContextMenuState | null>(null);
  const [modalOverlayCount, setModalOverlayCount] = useState(0);
  const [passwordPrompt, setPasswordPrompt] = useState<VaultPasswordPromptPayload | null>(null);
  const [autofillState, setAutofillState] = useState<VaultAutofillStatePayload | null>(null);

  const readerContentRef = useRef<ReaderModeContent | null>(readerContent);
  readerContentRef.current = readerContent;

  const pushModalOverlay = useCallback(() => {
    setModalOverlayCount((c) => c + 1);
  }, []);

  const popModalOverlay = useCallback(() => {
    setModalOverlayCount((c) => Math.max(0, c - 1));
  }, []);

  // Ref-counted backwards-compatible setter for modal state tracking
  const setModalOverlayOpen = useCallback((open: boolean) => {
    setModalOverlayCount((c) => (open ? c + 1 : Math.max(0, c - 1)));
  }, []);

  const toggleSidebarPanel = useCallback((panel: Exclude<ExtendedSidebarPanel, 'none'>) => {
    setSidebarPanel((prev) => (prev === panel ? 'none' : panel));
  }, []);

  const focusOmnibox = useCallback(() => {
    setOmniboxFocusTrigger((n) => n + 1);
  }, []);

  const closeAllOverlays = useCallback(
    (activeTabId?: string | null) => {
      setActivePopover('none');
      setOmniboxDropdownOpen(false);
      setCommandPaletteOpen(false);
      setTabContextMenu(null);
      setReaderContent(null);
      setClearDataModalOpen(false);
      setVisualSwitcherOpen(false);
      setQrModalOpen(false);
      setModalOverlayCount(0);
      setFindBarOpen((wasOpen) => {
        if (wasOpen && activeTabId) {
          api.tabs.stopFind(activeTabId).catch(() => {});
        }
        return false;
      });
    },
    [api]
  );

  useEffect(() => {
    const unsubs = [
      api.on.dismissOverlays(() => closeAllOverlays()),
      api.on.vaultPasswordPrompt((payload) => {
        setPasswordPrompt(payload);
        if (payload) {
          setActivePopover('password');
        } else {
          setActivePopover((prev) => (prev === 'password' ? 'none' : prev));
        }
      }),
      api.on.vaultAutofillState((payload) => {
        setAutofillState(payload);
        if (payload?.showPicker && !payload.locked && payload.entries.length > 0) {
          setActivePopover('password');
        }
      }),
    ];
    return () => unsubs.forEach((u) => u());
  }, [api, closeAllOverlays]);

  const modalOverlayOpen = modalOverlayCount > 0;

  // Full-viewport overlays (Reader Mode) hide child WebView2; floating popovers/dropdowns/menus
  // render live at 60 FPS over playing video via Win32 SetWindowRgn cutouts (`setOverlayCutouts`).
  const hasOverlay = readerContent !== null;

  useEffect(() => {
    api.window.setOverlayVisible(hasOverlay).catch(() => {});
  }, [api, hasOverlay]);

  const dispatch = useMemo<OverlayInternalDispatch>(
    () => ({
      setActivePopover,
      setCommandPaletteOpen,
      setReaderContent,
      setAutofillState,
      readerContentRef,
    }),
    []
  );

  const value = useMemo<OverlayContextValue>(
    () => ({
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
      readerContent,
      setReaderContent,
      tabContextMenu,
      setTabContextMenu,
      modalOverlayCount,
      modalOverlayOpen,
      pushModalOverlay,
      popModalOverlay,
      setModalOverlayOpen,
      hasOverlay,
      passwordPrompt,
      setPasswordPrompt,
      autofillState,
      setAutofillState,
      closeAllOverlays,
    }),
    [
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
      readerContent,
      tabContextMenu,
      modalOverlayCount,
      modalOverlayOpen,
      pushModalOverlay,
      popModalOverlay,
      setModalOverlayOpen,
      hasOverlay,
      passwordPrompt,
      autofillState,
      closeAllOverlays,
    ]
  );

  return (
    <OverlayDispatchContext.Provider value={dispatch}>
      <OverlayContext.Provider value={value}>{children}</OverlayContext.Provider>
    </OverlayDispatchContext.Provider>
  );
};

const TabsProvider: React.FC<{ api: AetherAPI; children: React.ReactNode }> = ({
  api,
  children,
}) => {
  const settingsDispatch = useContext(SettingsDispatchContext)!;
  const telemetryDispatch = useContext(TelemetryDispatchContext)!;
  const overlayDispatch = useContext(OverlayDispatchContext)!;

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
  const [windowState, setWindowState] = useState<WindowState>({
    isMaximized: false,
    isFullScreen: false,
    isFocused: true,
    width: 1280,
    height: 800,
  });
  const [activeSiteSecurity, setActiveSiteSecurity] = useState<SiteSecurityInfo | null>(null);
  const [downloads, setDownloads] = useState<DownloadItem[]>([]);
  const [bookmarks, setBookmarks] = useState<Bookmark[]>([]);
  const [findResult, setFindResult] = useState<FindInPageResult | null>(null);
  const [translateStates, setTranslateStates] = useState<Record<string, TranslateStatePayload>>({});
  const [uncleanShutdown, setUncleanShutdown] = useState(false);

  const dismissCrashBanner = useCallback(() => setUncleanShutdown(false), []);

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

  const activeTabRef = useRef(activeTab);
  activeTabRef.current = activeTab;
  const workspaceTabsRef = useRef(workspaceTabs);
  workspaceTabsRef.current = workspaceTabs;

  const activeTabIdForSec = activeTab?.id ?? null;
  const activeTabUrlForSec = activeTab?.url ?? null;

  const refreshSiteSecurity = useCallback(async () => {
    if (!activeTabIdForSec || !activeTabUrlForSec) {
      setActiveSiteSecurity(null);
      return;
    }
    try {
      const info = await api.security.getSiteInfo(activeTabUrlForSec, activeTabIdForSec);
      setActiveSiteSecurity(info);
    } catch {
      // ignore
    }
  }, [api, activeTabIdForSec, activeTabUrlForSec]);

  // Initial bootstrap & IPC subscriptions for core browser state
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
        setWindowState(snapshot.windowState);
        setUncleanShutdown(Boolean(snapshot.uncleanShutdown));
        if (snapshot.activeSiteSecurity) setActiveSiteSecurity(snapshot.activeSiteSecurity);
        setBookmarks(bms);
        setDownloads(dls);
        settingsDispatch.setSettings(snapshot.settings);
        telemetryDispatch.setShieldStats(snapshot.shieldStats);
        if (met) telemetryDispatch.setMetrics(met);
        api.boosts
          .list()
          .then((b) => mounted && settingsDispatch.setBoosts(b))
          .catch((err) => {
            console.warn('[useBrowserStore] Failed to load site boosts:', err);
          });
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
      api.on.downloadsUpdated((d) => setDownloads(d)),
      api.on.findInPageResult((r) => setFindResult(r)),
      api.on.translateState((payload) => {
        if (!payload?.tabId) return;
        setTranslateStates((prev) => ({ ...prev, [payload.tabId]: payload }));
      }),
    ];

    return () => {
      mounted = false;
      unsubs.forEach((u) => u());
    };
  }, [api, settingsDispatch, telemetryDispatch]);

  // Apply subtle workspace tint to the Unified Atmospheric Frame
  useEffect(() => {
    if (typeof document === 'undefined') return;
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

  // Refresh site security info and vault autofill state when active tab ID or URL changes
  useEffect(() => {
    refreshSiteSecurity();
    if (!activeTabIdForSec) {
      overlayDispatch.setAutofillState(null);
      return;
    }
    api.vault
      .getAutofillState(activeTabIdForSec)
      .then((st) => overlayDispatch.setAutofillState(st))
      .catch(() => {});
  }, [activeTabIdForSec, activeTabUrlForSec, refreshSiteSecurity, api, overlayDispatch]);

  const toggleReaderMode = useCallback(async () => {
    if (overlayDispatch.readerContentRef.current) {
      overlayDispatch.setReaderContent(null);
      return;
    }
    const currentTab = activeTabRef.current;
    if (!currentTab || currentTab.url.startsWith('aether://')) {
      telemetryDispatch.showToast('Reader Mode is available on web articles');
      return;
    }
    try {
      const content = await api.tabs.getReaderContent(currentTab.id);
      if (content) {
        overlayDispatch.setReaderContent(content);
      } else {
        telemetryDispatch.showToast('Could not extract readable article from this page');
      }
    } catch {
      telemetryDispatch.showToast('Reader Mode unavailable for this page');
    }
  }, [api, overlayDispatch, telemetryDispatch]);

  const openInternalPage = useCallback(
    async (page: string) => {
      const targetUrl = page.startsWith('aether://') ? page : `aether://${page}`;
      const existing = workspaceTabsRef.current.find((t) => t.url === targetUrl);
      if (existing) {
        await api.tabs.activate(existing.id);
      } else {
        await api.tabs.create({ url: targetUrl, activate: true });
      }
      overlayDispatch.setActivePopover('none');
      overlayDispatch.setCommandPaletteOpen(false);
    },
    [api, overlayDispatch]
  );

  const closeTabsToRight = useCallback(
    async (tabId: string) => api.tabs.closeToRight(tabId),
    [api]
  );

  const value = useMemo<TabsContextValue>(
    () => ({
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
      windowState,
      activeSiteSecurity,
      downloads,
      bookmarks,
      findResult,
      translateStates,
      uncleanShutdown,
      dismissCrashBanner,
      refreshBookmarks,
      refreshSiteSecurity,
      openInternalPage,
      toggleReaderMode,
      closeTabsToRight,
    }),
    [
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
      windowState,
      activeSiteSecurity,
      downloads,
      bookmarks,
      findResult,
      translateStates,
      uncleanShutdown,
      dismissCrashBanner,
      refreshBookmarks,
      refreshSiteSecurity,
      openInternalPage,
      toggleReaderMode,
      closeTabsToRight,
    ]
  );

  return <TabsContext.Provider value={value}>{children}</TabsContext.Provider>;
};

const PermissionPromptProvider: React.FC<{ api: AetherAPI; children: React.ReactNode }> = ({
  api,
  children,
}) => {
  const settingsDispatch = useContext(SettingsDispatchContext);
  const [queue, setQueue] = useState<PermissionPromptPayload[]>([]);
  const queueRef = useRef<PermissionPromptPayload[]>(queue);
  queueRef.current = queue;

  useEffect(() => {
    return api.on.permissionPrompt((payload) => {
      if (!payload?.requestId) return;
      setQueue((prev) => {
        if (prev.some((p) => p.requestId === payload.requestId)) return prev;
        return [...prev, payload];
      });
    });
  }, [api]);

  const respondPermissionPrompt = useCallback(
    async (decision: PermissionDecision, remember = false) => {
      const prompt = queueRef.current[0];
      if (!prompt) return;
      queueRef.current = queueRef.current.slice(1);
      setQueue((prev) => prev.filter((p) => p.requestId !== prompt.requestId));
      try {
        await api.security.respondPermissionPrompt({
          requestId: prompt.requestId,
          origin: prompt.origin,
          permission: prompt.permission,
          decision,
          remember,
        });
      } catch (err) {
        console.warn('[useBrowserStore] Failed to respond to permission prompt:', err);
      }
    },
    [api]
  );

  const dismissPermissionPrompt = useCallback(() => {
    const prompt = queueRef.current[0];
    if (!prompt) return;
    queueRef.current = queueRef.current.slice(1);
    setQueue((prev) => prev.filter((p) => p.requestId !== prompt.requestId));
    api.security
      .respondPermissionPrompt({
        requestId: prompt.requestId,
        origin: prompt.origin,
        permission: prompt.permission,
        decision: 'deny',
        remember: false,
      })
      .catch(() => {});
  }, [api]);

  const toggleForgetfulDomain = useCallback(
    async (domain: string): Promise<ForgetfulDomainToggleResult> => {
      const res = await api.security.toggleForgetfulDomain(domain);
      if (settingsDispatch) {
        settingsDispatch.setSettings((prev) => ({
          ...prev,
          shield: {
            ...prev.shield,
            forgetfulDomains: res.forgetfulDomains,
          },
        }));
      }
      return res;
    },
    [api, settingsDispatch]
  );

  const currentPrompt = queue[0] ?? null;
  const pendingCount = queue.length;

  const value = useMemo<PermissionPromptContextValue>(
    () => ({
      currentPrompt,
      pendingCount,
      respondPermissionPrompt,
      dismissPermissionPrompt,
      toggleForgetfulDomain,
    }),
    [
      currentPrompt,
      pendingCount,
      respondPermissionPrompt,
      dismissPermissionPrompt,
      toggleForgetfulDomain,
    ]
  );

  return (
    <PermissionPromptContext.Provider value={value}>
      {children}
    </PermissionPromptContext.Provider>
  );
};

const AppUpdateProvider: React.FC<{ api: AetherAPI; children: React.ReactNode }> = ({
  api,
  children,
}) => {
  const [updateState, setUpdateState] = useState<AppUpdateState>(DEFAULT_APP_UPDATE_STATE);
  const [bannerDismissed, setBannerDismissed] = useState(false);

  useEffect(() => {
    let active = true;
    api.updater
      .getState()
      .then((state) => {
        if (active && state) setUpdateState(state);
      })
      .catch(() => {});

    const unsub = api.on.appUpdateState((next) => {
      setUpdateState(next);
      if (next.status === 'available' || next.status === 'ready') {
        setBannerDismissed(false);
      }
    });
    return () => {
      active = false;
      unsub();
    };
  }, [api]);

  const dismissBanner = useCallback(() => setBannerDismissed(true), []);

  const checkForUpdates = useCallback(async () => {
    setBannerDismissed(false);
    try {
      const next = await api.updater.check();
      setUpdateState(next);
      return next;
    } catch {
      return null;
    }
  }, [api]);

  const downloadUpdate = useCallback(async () => {
    setBannerDismissed(false);
    try {
      const next = await api.updater.download();
      setUpdateState(next);
      return next;
    } catch {
      return null;
    }
  }, [api]);

  const installAndRestart = useCallback(async () => {
    try {
      const res = await api.updater.installAndRestart();
      return Boolean(res?.ok);
    } catch {
      return false;
    }
  }, [api]);

  const value = useMemo<AppUpdateContextValue>(
    () => ({
      updateState,
      bannerDismissed,
      dismissBanner,
      checkForUpdates,
      downloadUpdate,
      installAndRestart,
    }),
    [
      updateState,
      bannerDismissed,
      dismissBanner,
      checkForUpdates,
      downloadUpdate,
      installAndRestart,
    ]
  );

  return <AppUpdateContext.Provider value={value}>{children}</AppUpdateContext.Provider>;
};

export const BrowserProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const api = useMemo(() => getAetherAPI(), []);

  return (
    <SettingsProvider api={api}>
      <TelemetryProvider api={api}>
        <OverlayProvider api={api}>
          <PermissionPromptProvider api={api}>
            <AppUpdateProvider api={api}>
              <TabsProvider api={api}>{children}</TabsProvider>
            </AppUpdateProvider>
          </PermissionPromptProvider>
        </OverlayProvider>
      </TelemetryProvider>
    </SettingsProvider>
  );
};

// ---------------------------------------------------------------------------
// Granular Hooks (Zero unnecessary re-renders!)
// ---------------------------------------------------------------------------

export function useSettings(): SettingsContextValue {
  const ctx = useContext(SettingsContext);
  if (!ctx) throw new Error('useSettings must be used inside BrowserProvider');
  return ctx;
}

export function useMetrics(): MetricsContextValue {
  const ctx = useContext(MetricsContext);
  if (!ctx) throw new Error('useMetrics must be used inside BrowserProvider');
  return ctx;
}

export function useShieldStats(): ShieldStatsContextValue {
  const ctx = useContext(ShieldStatsContext);
  if (!ctx) throw new Error('useShieldStats must be used inside BrowserProvider');
  return ctx;
}

export function useToast(): ToastActionsContextValue {
  const ctx = useContext(ToastActionsContext);
  if (!ctx) throw new Error('useToast must be used inside BrowserProvider');
  return ctx;
}

export function useToastList(): ToastListContextValue {
  const ctx = useContext(ToastListContext);
  if (!ctx) throw new Error('useToastList must be used inside BrowserProvider');
  return ctx;
}

export function useFocusTimer(): FocusTimerContextValue {
  const ctx = useContext(FocusTimerContext);
  if (!ctx) throw new Error('useFocusTimer must be used inside BrowserProvider');
  return ctx;
}

export function useStatusBar(): StatusBarContextValue {
  const ctx = useContext(StatusBarContext);
  if (!ctx) throw new Error('useStatusBar must be used inside BrowserProvider');
  return ctx;
}

export function useTelemetry(): TelemetryContextValue {
  const { metrics } = useMetrics();
  const { shieldStats, recentBlocked } = useShieldStats();
  const { statusBarText } = useStatusBar();
  const { focusTimer, toggleFocusTimer, resetFocusTimer, setFocusTimerPreset } = useFocusTimer();
  const { toasts } = useToastList();
  const { showToast, dismissToast } = useToast();

  return useMemo<TelemetryContextValue>(
    () => ({
      metrics,
      shieldStats,
      recentBlocked,
      statusBarText,
      focusTimer,
      toggleFocusTimer,
      resetFocusTimer,
      setFocusTimerPreset,
      toasts,
      showToast,
      dismissToast,
    }),
    [
      metrics,
      shieldStats,
      recentBlocked,
      statusBarText,
      focusTimer,
      toggleFocusTimer,
      resetFocusTimer,
      setFocusTimerPreset,
      toasts,
      showToast,
      dismissToast,
    ]
  );
}

export function useOverlay(): OverlayContextValue {
  const ctx = useContext(OverlayContext);
  if (!ctx) throw new Error('useOverlay must be used inside BrowserProvider');
  return ctx;
}

export function useTabs(): TabsContextValue {
  const ctx = useContext(TabsContext);
  if (!ctx) throw new Error('useTabs must be used inside BrowserProvider');
  return ctx;
}

export function usePermissionPrompt(): PermissionPromptContextValue {
  const ctx = useContext(PermissionPromptContext);
  if (!ctx) throw new Error('usePermissionPrompt must be used inside BrowserProvider');
  return ctx;
}

export function useAppUpdate(): AppUpdateContextValue {
  const ctx = useContext(AppUpdateContext);
  if (!ctx) throw new Error('useAppUpdate must be used inside BrowserProvider');
  return ctx;
}

// ---------------------------------------------------------------------------
// Backwards-Compatible Aggregated Hook (`useBrowser` & `useBrowserStore`)
// ---------------------------------------------------------------------------

export interface BrowserContextValue
  extends Omit<SettingsContextValue, 'updateSiteBoost' | 'resetSiteBoost'>,
    TelemetryContextValue,
    Omit<OverlayContextValue, 'closeAllOverlays'>,
    TabsContextValue {
  updateSiteBoost: (origin: string, config: SiteBoostConfig) => Promise<void>;
  resetSiteBoost: (origin: string) => Promise<void>;
  closeAllOverlays: () => void;
}

export function useBrowser(): BrowserContextValue {
  const settingsCtx = useSettings();
  const telemetryCtx = useTelemetry();
  const overlayCtx = useOverlay();
  const tabsCtx = useTabs();

  const updateSiteBoost = useCallback(
    (origin: string, config: SiteBoostConfig) =>
      settingsCtx.updateSiteBoost(origin, config, tabsCtx.activeTabId),
    [settingsCtx, tabsCtx.activeTabId]
  );

  const resetSiteBoost = useCallback(
    (origin: string) => settingsCtx.resetSiteBoost(origin, tabsCtx.activeTabId),
    [settingsCtx, tabsCtx.activeTabId]
  );

  const closeAllOverlays = useCallback(
    () => overlayCtx.closeAllOverlays(tabsCtx.activeTabId),
    [overlayCtx, tabsCtx.activeTabId]
  );

  return useMemo<BrowserContextValue>(
    () => ({
      ...settingsCtx,
      ...telemetryCtx,
      ...overlayCtx,
      ...tabsCtx,
      updateSiteBoost,
      resetSiteBoost,
      closeAllOverlays,
    }),
    [
      settingsCtx,
      telemetryCtx,
      overlayCtx,
      tabsCtx,
      updateSiteBoost,
      resetSiteBoost,
      closeAllOverlays,
    ]
  );
}

export const useBrowserStore = useBrowser;
