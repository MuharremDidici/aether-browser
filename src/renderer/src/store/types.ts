import type React from 'react';
import type { AetherAPI } from '@shared/ipc';
import type {
  AppUpdateState,
  Bookmark,
  BrowserProfile,
  BrowserSettings,
  DownloadItem,
  ExtensionInstallResult,
  FindInPageResult,
  GlanceState,
  InstalledExtension,
  PersonaPreset,
  ProfileSwitchResult,
  ProfilesManifest,
  ReaderModeContent,
  ScreenshotResult,
  SidebarAppState,
  SidebarPanel,
  SiteBoostConfig,
  SplitViewState,
  SystemMetrics,
  Tab,
  TabFolder,
  TabGroup,
  TabGroupColor,
  ThemeMode,
  TranslateStatePayload,
  WindowState,
  Workspace,
} from '@shared/types';
import type { LanguageCode } from '../i18n/types';
import type {
  BlockedRequestEvent,
  ForgetfulDomainToggleResult,
  InlineAutofillKind,
  InlineAutofillRequest,
  InlineAutofillResult,
  PermissionDecision,
  PermissionPromptPayload,
  ShieldStats,
  SiteSecurityInfo,
  TunnelConfig,
  TunnelMode,
  TunnelStatus,
  TunnelTestResult,
  VaultAddress,
  VaultAddressInput,
  VaultAutofillStatePayload,
  VaultCard,
  VaultCardInput,
  VaultCardSummary,
  VaultPasswordPromptPayload,
} from '@shared/security-types';

export type ActivePopover =
  | 'none'
  | 'control-center'
  | 'site-info'
  | 'shield'
  | 'eco'
  | 'tunnel'
  | 'workspace'
  | 'menu'
  | 'tab-search'
  | 'translate'
  | 'boost'
  | 'focus-timer'
  | 'media'
  | 'screenshot'
  | 'password'
  | 'downloads';

export interface FocusTimerState {
  running: boolean;
  secondsLeft: number;
  presetMinutes: number;
}

export type ExtendedSidebarPanel = SidebarPanel;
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

// ---------------------------------------------------------------------------
// 1. Settings Context
// ---------------------------------------------------------------------------

export interface SettingsCoreContextValue {
  settings: BrowserSettings;
  accentId: string;
  setAccentId: (id: string) => void;
  customAccentHex: string;
  setCustomAccentHex: (hex: string) => void;
  hydrated?: boolean;
  applyPersonaPreset?: (preset: PersonaPreset) => Promise<void>;
}

export interface BoostsContextValue {
  boosts: Record<string, SiteBoostConfig>;
  updateSiteBoost: (origin: string, config: SiteBoostConfig, tabId?: string | null) => Promise<void>;
  resetSiteBoost: (origin: string, tabId?: string | null) => Promise<void>;
}

export interface SettingsContextValue extends SettingsCoreContextValue, BoostsContextValue {
  api: AetherAPI;
}

export interface SettingsInternalDispatch {
  setSettings: React.Dispatch<React.SetStateAction<BrowserSettings>>;
  setBoosts: React.Dispatch<React.SetStateAction<Record<string, SiteBoostConfig>>>;
  syncAccentFromSettings: (next: BrowserSettings) => void;
  setWorkspaceThemeOverride: (
    themeOverride?: ThemeMode | '',
    accentOverride?: string,
    workspaceColor?: TabGroupColor
  ) => void;
  setPrivateModeOverride?: (isPrivate: boolean) => void;
  markSettingsHydrated?: () => void;
  langRef: React.MutableRefObject<LanguageCode>;
  settingsPushedSeqRef?: React.MutableRefObject<number>;
  boostsEpochRef?: React.MutableRefObject<number>;
}

// ---------------------------------------------------------------------------
// 2. Telemetry Contexts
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

export interface TelemetryInternalDispatch {
  setMetrics: React.Dispatch<React.SetStateAction<SystemMetrics | null>>;
  setShieldStats: React.Dispatch<React.SetStateAction<ShieldStats>>;
  setStatusBarText: React.Dispatch<React.SetStateAction<string>>;
  showToast: (msg: string, tone?: ToastTone) => void;
  shieldStatsPushedSeqRef?: React.MutableRefObject<number>;
}

// ---------------------------------------------------------------------------
// 3. Overlay Context
// ---------------------------------------------------------------------------

export interface OmniboxOverlayContextValue {
  omniboxDropdownOpen: boolean;
  setOmniboxDropdownOpen: (open: boolean) => void;
  omniboxFocusTrigger: number;
  focusOmnibox: () => void;
}

export interface OmniboxOverlayInternalDispatch {
  setOmniboxDropdownOpen: (open: boolean) => void;
  focusOmnibox: () => void;
  omniboxDropdownOpenRef: React.RefObject<boolean>;
}

export interface OverlayContextValue {
  sidebarPanel: ExtendedSidebarPanel;
  setSidebarPanel: (panel: ExtendedSidebarPanel) => void;
  toggleSidebarPanel: (panel: Exclude<ExtendedSidebarPanel, 'none'>) => void;
  verticalTabsCollapsed: boolean;
  setVerticalTabsCollapsed: (collapsed: boolean) => void;
  glassDrawerOpen?: boolean;
  setGlassDrawerOpen?: (open: boolean) => void;
  activePopover: ActivePopover;
  setActivePopover: (popover: ActivePopover) => void;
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
  regionCaptureOpen: boolean;
  setRegionCaptureOpen: (open: boolean) => void;
  lastScreenshot: ScreenshotResult | null;
  setLastScreenshot: (result: ScreenshotResult | null) => void;
  readerContent: ReaderModeContent | null;
  setReaderContent: (content: ReaderModeContent | null) => void;
  tabContextMenu: TabContextMenuState | null;
  setTabContextMenu: (menu: TabContextMenuState | null) => void;
  hasOverlay: boolean;
  passwordPrompt: VaultPasswordPromptPayload | null;
  setPasswordPrompt: (prompt: VaultPasswordPromptPayload | null) => void;
  autofillState: VaultAutofillStatePayload | null;
  setAutofillState: (state: VaultAutofillStatePayload | null) => void;
  closeAllOverlays: (activeTabId?: string | null) => void;
  registerDismissHandler?: (handler: () => void) => () => void;
  cutoutCacheVersion?: number;
  invalidateCutouts?: () => void;
  isFullscreen?: boolean;
  glance?: GlanceState;
  openGlance?: (url: string, sourceTabId?: string | null) => Promise<void>;
  closeGlance?: () => Promise<void>;
  promoteGlanceToTab?: () => Promise<void>;
  promoteGlanceToSplit?: () => Promise<void>;
}

export interface CutoutVersionContextValue {
  cutoutCacheVersion: number;
  invalidateCutouts: () => void;
}

export interface AutofillOverlayContextValue {
  autofillState: VaultAutofillStatePayload | null;
  setAutofillState: (state: VaultAutofillStatePayload | null) => void;
  passwordPrompt: VaultPasswordPromptPayload | null;
  setPasswordPrompt: (prompt: VaultPasswordPromptPayload | null) => void;
  lastScreenshot: ScreenshotResult | null;
  setLastScreenshot: (result: ScreenshotResult | null) => void;
}

export type OverlayCoreContextValue = Omit<
  OverlayContextValue,
  | 'lastScreenshot'
  | 'setLastScreenshot'
  | 'passwordPrompt'
  | 'setPasswordPrompt'
  | 'autofillState'
  | 'setAutofillState'
  | 'cutoutCacheVersion'
>;

export interface OverlayActionsContextValue {
  setSidebarPanel: (panel: ExtendedSidebarPanel) => void;
  toggleSidebarPanel: (panel: Exclude<ExtendedSidebarPanel, 'none'>) => void;
  setVerticalTabsCollapsed: (collapsed: boolean) => void;
  setGlassDrawerOpen: (open: boolean) => void;
  setActivePopover: (popover: ActivePopover) => void;
  focusOmnibox: () => void;
  setCommandPaletteOpen: (open: boolean) => void;
  setFindBarOpen: (open: boolean) => void;
  setClearDataModalOpen: (open: boolean) => void;
  setZenMode: (zen: boolean) => void;
  setVisualSwitcherOpen: (open: boolean) => void;
  setQrModalOpen: (open: boolean) => void;
  setRegionCaptureOpen: (open: boolean) => void;
  setReaderContent: (content: ReaderModeContent | null) => void;
  setTabContextMenu: (menu: TabContextMenuState | null) => void;
  closeAllOverlays: (activeTabId?: string | null) => void;
  registerDismissHandler: (handler: () => void) => () => void;
  invalidateCutouts: () => void;
  openGlance: (url: string, sourceTabId?: string | null) => Promise<void>;
  closeGlance: () => Promise<void>;
  promoteGlanceToTab: () => Promise<void>;
  promoteGlanceToSplit: () => Promise<void>;
}

export interface PopoverStateContextValue {
  activePopover: ActivePopover;
  setActivePopover: (popover: ActivePopover) => void;
}

export interface FindBarStateContextValue {
  findBarOpen: boolean;
  setFindBarOpen: (open: boolean) => void;
}

export interface SidebarStateContextValue {
  sidebarPanel: ExtendedSidebarPanel;
  setSidebarPanel: (panel: ExtendedSidebarPanel) => void;
  toggleSidebarPanel: (panel: Exclude<ExtendedSidebarPanel, 'none'>) => void;
  verticalTabsCollapsed: boolean;
  setVerticalTabsCollapsed: (collapsed: boolean) => void;
  glassDrawerOpen: boolean;
  setGlassDrawerOpen: (open: boolean) => void;
}

export interface GlanceStateContextValue {
  glance: GlanceState;
  openGlance: (url: string, sourceTabId?: string | null) => Promise<void>;
  closeGlance: () => Promise<void>;
  promoteGlanceToTab: () => Promise<void>;
  promoteGlanceToSplit: () => Promise<void>;
}

export interface ModalOverlayStateContextValue {
  commandPaletteOpen: boolean;
  clearDataModalOpen: boolean;
  zenMode: boolean;
  visualSwitcherOpen: boolean;
  qrModalOpen: boolean;
  regionCaptureOpen: boolean;
  readerContent: ReaderModeContent | null;
  tabContextMenu: TabContextMenuState | null;
  hasOverlay: boolean;
}

export interface FullscreenStateContextValue {
  isFullscreen: boolean;
}

export interface OverlayInternalDispatch {
  setActivePopover: React.Dispatch<React.SetStateAction<ActivePopover>>;
  setCommandPaletteOpen: React.Dispatch<React.SetStateAction<boolean>>;
  setReaderContent: React.Dispatch<React.SetStateAction<ReaderModeContent | null>>;
  setAutofillState: React.Dispatch<React.SetStateAction<VaultAutofillStatePayload | null>>;
  readerContentRef: React.RefObject<ReaderModeContent | null>;
  autofillReqSeqRef?: React.MutableRefObject<number>;
}

// ---------------------------------------------------------------------------
// 4. Split Tab & Chrome Contexts
// ---------------------------------------------------------------------------

export interface DownloadsContextValue {
  downloads: DownloadItem[];
  hasUnreadDownload: boolean;
  clearUnreadDownload: () => void;
}

export interface WindowStateContextValue {
  windowState: WindowState;
}

export interface SiteSecurityContextValue {
  activeSiteSecurity: SiteSecurityInfo | null;
  refreshSiteSecurity: () => Promise<void>;
}

export interface BookmarksContextValue {
  bookmarks: Bookmark[];
  refreshBookmarks: () => Promise<void>;
}

export interface BookmarksActionsContextValue {
  refreshBookmarks: () => Promise<void>;
}

export interface FindResultContextValue {
  findResult: FindInPageResult | null;
}

export interface TranslateStatesContextValue {
  translateStates: Record<string, TranslateStatePayload>;
}

export interface TabsActionsContextValue {
  retryBootstrap: () => void;
  dismissCrashBanner: () => void;
  openInternalPage: (page: string) => Promise<void>;
  toggleReaderMode: () => Promise<void>;
  closeTabsToRight: (tabId: string) => Promise<number>;
}

export interface ActiveTabContextValue {
  activeTabId: string | null;
  activeTab: Tab | null;
}

export interface TabsListContextValue {
  ready: boolean;
  tabs: Tab[];
  workspaceTabs: Tab[];
  visibleTabs: Tab[];
  essentialsTabs: Tab[];
  workspacePinnedTabs: Tab[];
  todayTabs: Tab[];
  tabFolders: TabFolder[];
  tabStripScope: 'workspace' | 'unified';
  lockedWorkspaceIds: string[];
  tabGroups: TabGroup[];
  workspaces: Workspace[];
  activeWorkspaceId: string;
  activeWorkspace: Workspace | null;
  splitView: SplitViewState;
  uncleanShutdown: boolean;
  bootstrapError: string | null;
}

export interface TabsCoreContextValue {
  ready: boolean;
  tabs: Tab[];
  workspaceTabs: Tab[];
  visibleTabs?: Tab[];
  essentialsTabs?: Tab[];
  workspacePinnedTabs?: Tab[];
  todayTabs?: Tab[];
  tabFolders?: TabFolder[];
  tabStripScope?: 'workspace' | 'unified';
  lockedWorkspaceIds?: string[];
  activeTabId: string | null;
  activeTab: Tab | null;
  tabGroups: TabGroup[];
  workspaces: Workspace[];
  activeWorkspaceId: string;
  activeWorkspace: Workspace | null;
  splitView: SplitViewState;
  uncleanShutdown: boolean;
  bootstrapError?: string | null;
  retryBootstrap?: () => void;
  dismissCrashBanner: () => void;
  openInternalPage: (page: string) => Promise<void>;
  toggleReaderMode: () => Promise<void>;
  closeTabsToRight: (tabId: string) => Promise<number>;
}

export interface TabsContextValue
  extends TabsCoreContextValue,
    DownloadsContextValue,
    WindowStateContextValue,
    SiteSecurityContextValue,
    BookmarksContextValue,
    FindResultContextValue,
    TranslateStatesContextValue {}

// ---------------------------------------------------------------------------
// 5. Permission Prompt & Forgetful Domain Context
// ---------------------------------------------------------------------------

export interface PermissionPromptContextValue {
  currentPrompt: PermissionPromptPayload | null;
  pendingCount: number;
  respondPermissionPrompt: (decision: PermissionDecision, remember?: boolean) => Promise<void>;
  dismissPermissionPrompt: () => void;
  toggleForgetfulDomain: (domain: string) => Promise<ForgetfulDomainToggleResult>;
}

// ---------------------------------------------------------------------------
// 6. App Auto-Updater Context
// ---------------------------------------------------------------------------

export interface AppUpdateContextValue {
  updateState: AppUpdateState;
  bannerDismissed: boolean;
  dismissBanner: () => void;
  checkForUpdates: () => Promise<AppUpdateState | null>;
  downloadUpdate: () => Promise<AppUpdateState | null>;
  installAndRestart: () => Promise<boolean>;
}

// ---------------------------------------------------------------------------
// 7. Aether Tunnel Context
// ---------------------------------------------------------------------------

export interface TunnelContextValue {
  tunnelStatus: TunnelStatus;
  tunnelConfig: TunnelConfig;
  tunnelTesting: boolean;
  lastTestResult: TunnelTestResult | null;
  setTunnelMode: (mode: TunnelMode) => Promise<TunnelStatus | null>;
  quickToggleTunnel: () => Promise<TunnelStatus | null>;
  updateTunnelConfig: (patch: Partial<TunnelConfig>) => Promise<TunnelStatus | null>;
  newTorCircuit: () => Promise<boolean>;
  testTunnelConnection: () => Promise<TunnelTestResult | null>;
}

// ---------------------------------------------------------------------------
// 8. Wave 7 Contexts (Extensions, Profiles, Docked Sidebar App, Vault Cards/Addresses & Inline Autofill)
// ---------------------------------------------------------------------------

export interface ExtensionsContextValue {
  extensions: InstalledExtension[];
  extensionsLoading: boolean;
  refreshExtensions: () => Promise<InstalledExtension[]>;
  installUnpackedExtension: (path?: string) => Promise<ExtensionInstallResult | null>;
  installArchiveExtension: (path?: string) => Promise<ExtensionInstallResult | null>;
  toggleExtension: (id: string, enabled: boolean) => Promise<boolean>;
  removeExtension: (id: string) => Promise<boolean>;
}

export interface ProfilesContextValue {
  profilesManifest: ProfilesManifest;
  profiles: BrowserProfile[];
  activeProfileId: string;
  activeProfile: BrowserProfile | null;
  refreshProfiles: () => Promise<ProfilesManifest | null>;
  createProfile: (
    input: string | { name: string; avatarColor?: string; avatarEmoji?: string }
  ) => Promise<BrowserProfile | null>;
  updateProfile: (patch: {
    id: string;
    name?: string;
    avatarColor?: string;
    avatarEmoji?: string;
  }) => Promise<BrowserProfile | null>;
  deleteProfile: (id: string) => Promise<boolean>;
  switchProfile: (id: string) => Promise<ProfileSwitchResult | null>;
}

export interface SidebarAppContextValue {
  sidebarAppState: SidebarAppState;
  openSidebarApp: (appId: string, url: string, width?: number) => Promise<SidebarAppState | null>;
  closeSidebarApp: () => Promise<SidebarAppState | null>;
  resizeSidebarApp: (width: number) => Promise<SidebarAppState | null>;
  navigateSidebarApp: (url: string) => Promise<SidebarAppState | null>;
}

export interface VaultAutofillContextValue {
  vaultCards: VaultCardSummary[];
  vaultAddresses: VaultAddress[];
  inlineAutofillPrompt: InlineAutofillRequest | null;
  refreshVaultCardsAndAddresses: () => Promise<void>;
  getVaultCard: (id: string) => Promise<VaultCard | null>;
  saveVaultCard: (card: VaultCardInput) => Promise<VaultCardSummary | null>;
  deleteVaultCard: (id: string) => Promise<boolean>;
  saveVaultAddress: (address: VaultAddressInput) => Promise<VaultAddress | null>;
  deleteVaultAddress: (id: string) => Promise<boolean>;
  triggerInlineAutofill: (params: {
    tabId?: string;
    kind: InlineAutofillKind;
    itemId?: string;
  }) => Promise<InlineAutofillResult>;
  dismissInlineAutofillPrompt: () => void;
}

// ---------------------------------------------------------------------------
// 9. Backwards-Compatible Aggregated Context
// ---------------------------------------------------------------------------

export interface BrowserContextValue
  extends Omit<SettingsContextValue, 'updateSiteBoost' | 'resetSiteBoost'>,
    TelemetryContextValue,
    OmniboxOverlayContextValue,
    Omit<OverlayContextValue, 'closeAllOverlays' | 'focusOmnibox'>,
    TabsContextValue,
    ExtensionsContextValue,
    ProfilesContextValue,
    SidebarAppContextValue,
    VaultAutofillContextValue {
  updateSiteBoost: (origin: string, config: SiteBoostConfig) => Promise<void>;
  resetSiteBoost: (origin: string) => Promise<void>;
  closeAllOverlays: () => void;
}
