import { createContext, useCallback, useContext, useMemo } from 'react';
import type React from 'react';
import { APP_VERSION } from '@shared/constants';
import type {
  AppUpdateState,
  BrowserSettings,
  ProfilesManifest,
  SidebarAppState,
  SiteBoostConfig,
  Tab,
  ThemeMode,
  Workspace,
} from '@shared/types';
import type { ShieldStats, TunnelConfig, TunnelStatus } from '@shared/security-types';
import { resolveScheduledTheme } from '../utils/theme';
import type { AetherAPI } from '@shared/ipc';
import type {
  AppUpdateContextValue,
  AutofillOverlayContextValue,
  BookmarksActionsContextValue,
  BookmarksContextValue,
  BoostsContextValue,
  BrowserContextValue,
  CutoutVersionContextValue,
  DownloadsContextValue,
  ExtensionsContextValue,
  FindResultContextValue,
  FocusTimerContextValue,
  MetricsContextValue,
  OmniboxOverlayContextValue,
  OmniboxOverlayInternalDispatch,
  OverlayContextValue,
  OverlayCoreContextValue,
  OverlayInternalDispatch,
  PermissionPromptContextValue,
  ProfilesContextValue,
  SettingsContextValue,
  SettingsCoreContextValue,
  SettingsInternalDispatch,
  ShieldStatsContextValue,
  SidebarAppContextValue,
  SiteSecurityContextValue,
  StatusBarContextValue,
  TabsContextValue,
  TabsCoreContextValue,
  TelemetryContextValue,
  TelemetryInternalDispatch,
  ToastActionsContextValue,
  ToastListContextValue,
  TranslateStatesContextValue,
  TunnelContextValue,
  VaultAutofillContextValue,
  WindowStateContextValue,
} from './types';

export const DEFAULT_SHIELD_STATS: ShieldStats = {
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

export const DEFAULT_APP_UPDATE_STATE: AppUpdateState = {
  status: 'idle',
  currentVersion: APP_VERSION,
  downloadedBytes: 0,
  totalBytes: 0,
  percent: 0,
  sha256Verified: false,
};

export const DEFAULT_TUNNEL_CONFIG: TunnelConfig = {
  mode: 'off',
  autoConnectOnStart: false,
  dpiSplitSni: true,
  dpiChunkSize: 2,
  blockLanInTor: true,
  torExitCountry: '',
  customProxyUrl: '',
};

export const DEFAULT_TUNNEL_STATUS: TunnelStatus = {
  mode: 'off',
  state: 'off',
  proxyPort: 0,
  torBootstrapPercent: 0,
  torStatusText: '',
  activeConnections: 0,
  bytesProxied: 0,
  dohProvider: 'cloudflare',
  lastError: null,
  torExitCountry: '',
  customProxyDisplay: '',
};

export const DEFAULT_PROFILES_MANIFEST: ProfilesManifest = {
  activeProfileId: 'default',
  profiles: [],
};

export const DEFAULT_SIDEBAR_APP_STATE: SidebarAppState = {
  open: false,
  appId: null,
  url: null,
  width: 360,
};

/**
 * Resolves effective theme and accent with workspace override > schedule > global precedence.
 */
export function resolveEffectiveThemeAndAccent(
  settings: Pick<
    BrowserSettings,
    | 'theme'
    | 'themeScheduleEnabled'
    | 'themeScheduleLightStart'
    | 'themeScheduleDarkStart'
    | 'themeScheduleLightTheme'
    | 'themeScheduleDarkTheme'
  >,
  accentId: string,
  customAccentHex: string,
  activeWorkspace?: Pick<Workspace, 'themeOverride' | 'accentOverride'> | null,
  now?: Date
): { effectiveTheme: ThemeMode; effectiveAccentId: string; effectiveCustomHex: string } {
  const wsTheme = activeWorkspace?.themeOverride;
  const effectiveTheme: ThemeMode = wsTheme
    ? wsTheme
    : settings.themeScheduleEnabled
      ? resolveScheduledTheme(settings, now)
      : settings.theme;
  const wsAccent = activeWorkspace?.accentOverride?.trim() ?? '';
  if (wsAccent) {
    if (wsAccent.startsWith('#')) {
      return { effectiveTheme, effectiveAccentId: 'custom', effectiveCustomHex: wsAccent };
    }
    return { effectiveTheme, effectiveAccentId: wsAccent, effectiveCustomHex: '' };
  }
  return { effectiveTheme, effectiveAccentId: accentId, effectiveCustomHex: customAccentHex };
}

// ---------------------------------------------------------------------------
// Context Instances
// ---------------------------------------------------------------------------

export const ApiContext = createContext<AetherAPI | null>(null);
export const SettingsCoreContext = createContext<SettingsCoreContextValue | null>(null);
export const BoostsContext = createContext<BoostsContextValue | null>(null);
export const SettingsContext = createContext<SettingsContextValue | null>(null);
export const SettingsDispatchContext = createContext<SettingsInternalDispatch | null>(null);

export const MetricsContext = createContext<MetricsContextValue | null>(null);
export const ShieldStatsContext = createContext<ShieldStatsContextValue | null>(null);
export const ToastActionsContext = createContext<ToastActionsContextValue | null>(null);
export const ToastListContext = createContext<ToastListContextValue | null>(null);
export const FocusTimerContext = createContext<FocusTimerContextValue | null>(null);
export const StatusBarContext = createContext<StatusBarContextValue | null>(null);
export const TelemetryDispatchContext = createContext<TelemetryInternalDispatch | null>(null);

export const OmniboxOverlayContext = createContext<OmniboxOverlayContextValue | null>(null);
export const OmniboxOverlayDispatchContext = createContext<OmniboxOverlayInternalDispatch | null>(
  null
);
export const CutoutVersionContext = createContext<CutoutVersionContextValue | null>(null);
export const AutofillOverlayContext = createContext<AutofillOverlayContextValue | null>(null);
export const OverlayCoreContext = createContext<OverlayCoreContextValue | null>(null);
export const OverlayContext = createContext<OverlayContextValue | null>(null);
export const OverlayDispatchContext = createContext<OverlayInternalDispatch | null>(null);

export const DownloadsContext = createContext<DownloadsContextValue | null>(null);
export const WindowStateContext = createContext<WindowStateContextValue | null>(null);
export const SiteSecurityContext = createContext<SiteSecurityContextValue | null>(null);
export const BookmarksContext = createContext<BookmarksContextValue | null>(null);
export const BookmarksActionsContext = createContext<BookmarksActionsContextValue | null>(null);
export const FindResultContext = createContext<FindResultContextValue | null>(null);
export const TranslateStatesContext = createContext<TranslateStatesContextValue | null>(null);
export interface TabMetricEntry {
  memoryKb: number;
  cpuPercent: number;
}

export type TabMetricsMap = Record<string, TabMetricEntry>;

export const TabsCoreContext = createContext<TabsCoreContextValue | null>(null);
export const TabsRefContext = createContext<React.RefObject<Tab[]> | null>(null);
export const TabMetricsContext = createContext<TabMetricsMap | null>(null);

export const PermissionPromptContext = createContext<PermissionPromptContextValue | null>(null);
export const AppUpdateContext = createContext<AppUpdateContextValue | null>(null);
export const TunnelContext = createContext<TunnelContextValue | null>(null);
export const ExtensionsContext = createContext<ExtensionsContextValue | null>(null);
export const ProfilesContext = createContext<ProfilesContextValue | null>(null);
export const SidebarAppContext = createContext<SidebarAppContextValue | null>(null);
export const VaultAutofillContext = createContext<VaultAutofillContextValue | null>(null);

// ---------------------------------------------------------------------------
// Granular Slice Hooks
// ---------------------------------------------------------------------------

export function useApi(): AetherAPI {
  const legacy = useContext(SettingsContext);
  const ctx = useContext(ApiContext);
  if (legacy?.api) return legacy.api;
  if (ctx) return ctx;
  throw new Error('useApi must be used inside BrowserProvider');
}

export function useSettingsCore(): SettingsCoreContextValue {
  const legacy = useContext(SettingsContext);
  const core = useContext(SettingsCoreContext);
  if (legacy) return legacy;
  if (core) return core;
  throw new Error('useSettingsCore must be used inside BrowserProvider');
}

export function useBoosts(): BoostsContextValue {
  const legacy = useContext(SettingsContext);
  const ctx = useContext(BoostsContext);
  if (legacy) return legacy;
  if (ctx) return ctx;
  throw new Error('useBoosts must be used inside BrowserProvider');
}

export function useSettingsDispatch(): SettingsInternalDispatch {
  const ctx = useContext(SettingsDispatchContext);
  if (!ctx) throw new Error('useSettingsDispatch must be used inside BrowserProvider');
  return ctx;
}

export function useSettings(): SettingsContextValue {
  const legacy = useContext(SettingsContext);
  const api = useContext(ApiContext);
  const core = useContext(SettingsCoreContext);
  const boostsCtx = useContext(BoostsContext);
  const composed = useMemo<SettingsContextValue | null>(
    () => (api && core && boostsCtx ? { api, ...core, ...boostsCtx } : null),
    [api, core, boostsCtx]
  );
  if (legacy) return legacy;
  if (composed) return composed;
  throw new Error('useSettings must be used inside BrowserProvider');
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

export function useOmniboxOverlay(): OmniboxOverlayContextValue {
  const ctx = useContext(OmniboxOverlayContext);
  if (!ctx) throw new Error('useOmniboxOverlay must be used inside BrowserProvider');
  return ctx;
}

export function useOmniboxOverlayDispatch(): OmniboxOverlayInternalDispatch {
  const ctx = useContext(OmniboxOverlayDispatchContext);
  if (!ctx) throw new Error('useOmniboxOverlayDispatch must be used inside BrowserProvider');
  return ctx;
}

export function useCutoutVersion(): CutoutVersionContextValue {
  const legacy = useContext(OverlayContext);
  const ctx = useContext(CutoutVersionContext);
  if (
    legacy &&
    typeof legacy.cutoutCacheVersion === 'number' &&
    typeof legacy.invalidateCutouts === 'function'
  ) {
    return {
      cutoutCacheVersion: legacy.cutoutCacheVersion,
      invalidateCutouts: legacy.invalidateCutouts,
    };
  }
  if (ctx) return ctx;
  throw new Error('useCutoutVersion must be used inside BrowserProvider');
}

export function useAutofillOverlay(): AutofillOverlayContextValue {
  const legacy = useContext(OverlayContext);
  const ctx = useContext(AutofillOverlayContext);
  if (legacy) return legacy;
  if (ctx) return ctx;
  throw new Error('useAutofillOverlay must be used inside BrowserProvider');
}

export function useOverlayCore(): OverlayCoreContextValue {
  const legacy = useContext(OverlayContext);
  const core = useContext(OverlayCoreContext);
  if (legacy) return legacy;
  if (core) return core;
  throw new Error('useOverlayCore must be used inside BrowserProvider');
}

export function useOverlay(): OverlayContextValue {
  const legacy = useContext(OverlayContext);
  const core = useContext(OverlayCoreContext);
  const cutout = useContext(CutoutVersionContext);
  const autofill = useContext(AutofillOverlayContext);
  const composed = useMemo<OverlayContextValue | null>(
    () =>
      core && cutout && autofill
        ? {
            ...core,
            cutoutCacheVersion: cutout.cutoutCacheVersion,
            invalidateCutouts: cutout.invalidateCutouts,
            ...autofill,
          }
        : null,
    [core, cutout, autofill]
  );
  if (legacy) return legacy;
  if (composed) return composed;
  throw new Error('useOverlay must be used inside BrowserProvider');
}

export function useDownloads(): DownloadsContextValue {
  const ctx = useContext(DownloadsContext);
  if (!ctx) throw new Error('useDownloads must be used inside BrowserProvider');
  return ctx;
}

export function useWindowState(): WindowStateContextValue {
  const ctx = useContext(WindowStateContext);
  if (!ctx) throw new Error('useWindowState must be used inside BrowserProvider');
  return ctx;
}

export function useSiteSecurity(): SiteSecurityContextValue {
  const ctx = useContext(SiteSecurityContext);
  if (!ctx) throw new Error('useSiteSecurity must be used inside BrowserProvider');
  return ctx;
}

export function useBookmarks(): BookmarksContextValue {
  const ctx = useContext(BookmarksContext);
  if (!ctx) throw new Error('useBookmarks must be used inside BrowserProvider');
  return ctx;
}

export function useBookmarksActions(): BookmarksActionsContextValue {
  const ctx = useContext(BookmarksActionsContext);
  if (!ctx) throw new Error('useBookmarksActions must be used inside BrowserProvider');
  return ctx;
}

export function useFindResult(): FindResultContextValue {
  const ctx = useContext(FindResultContext);
  if (!ctx) throw new Error('useFindResult must be used inside BrowserProvider');
  return ctx;
}

export function useTranslateStates(): TranslateStatesContextValue {
  const ctx = useContext(TranslateStatesContext);
  if (!ctx) throw new Error('useTranslateStates must be used inside BrowserProvider');
  return ctx;
}

export function useTabsCore(): TabsCoreContextValue {
  const ctx = useContext(TabsCoreContext);
  if (!ctx) throw new Error('useTabsCore must be used inside BrowserProvider');
  return ctx;
}

export function useTabsRef(): React.RefObject<Tab[]> {
  const ctx = useContext(TabsRefContext);
  if (!ctx) throw new Error('useTabsRef must be used inside BrowserProvider');
  return ctx;
}

export function useTabMetrics(): TabMetricsMap {
  const ctx = useContext(TabMetricsContext);
  if (!ctx) throw new Error('useTabMetrics must be used inside BrowserProvider');
  return ctx;
}

export function getEffectiveTabMetrics(
  tab: Pick<Tab, 'id' | 'memoryKB' | 'cpuPercent'>,
  tabMetrics?: TabMetricsMap | null
): { memoryKb: number; memoryKB: number; cpuPercent: number } {
  const live = tabMetrics?.[tab.id];
  const memoryKb = live ? live.memoryKb : tab.memoryKB;
  const cpuPercent = live ? live.cpuPercent : tab.cpuPercent;
  return { memoryKb, memoryKB: memoryKb, cpuPercent };
}

/**
 * Aggregated tabs hook retained for test backwards compatibility; UI components should prefer
 * narrow slice hooks (`useTabsCore`, `useDownloads`, `useBookmarks`, etc.).
 */
export function useTabs(): TabsContextValue {
  const core = useTabsCore();
  const { downloads, hasUnreadDownload, clearUnreadDownload } = useDownloads();
  const { windowState } = useWindowState();
  const { activeSiteSecurity, refreshSiteSecurity } = useSiteSecurity();
  const { bookmarks, refreshBookmarks } = useBookmarks();
  const { findResult } = useFindResult();
  const { translateStates } = useTranslateStates();

  return useMemo<TabsContextValue>(
    () => ({
      ...core,
      downloads,
      hasUnreadDownload,
      clearUnreadDownload,
      windowState,
      activeSiteSecurity,
      refreshSiteSecurity,
      bookmarks,
      refreshBookmarks,
      findResult,
      translateStates,
    }),
    [
      core,
      downloads,
      hasUnreadDownload,
      clearUnreadDownload,
      windowState,
      activeSiteSecurity,
      refreshSiteSecurity,
      bookmarks,
      refreshBookmarks,
      findResult,
      translateStates,
    ]
  );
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

export function useTunnel(): TunnelContextValue {
  const ctx = useContext(TunnelContext);
  if (!ctx) throw new Error('useTunnel must be used inside BrowserProvider');
  return ctx;
}

export function useExtensions(): ExtensionsContextValue {
  const ctx = useContext(ExtensionsContext);
  if (!ctx) throw new Error('useExtensions must be used inside BrowserProvider');
  return ctx;
}

export function useProfiles(): ProfilesContextValue {
  const ctx = useContext(ProfilesContext);
  if (!ctx) throw new Error('useProfiles must be used inside BrowserProvider');
  return ctx;
}

export function useSidebarApp(): SidebarAppContextValue {
  const ctx = useContext(SidebarAppContext);
  if (!ctx) throw new Error('useSidebarApp must be used inside BrowserProvider');
  return ctx;
}

export function useVaultAutofill(): VaultAutofillContextValue {
  const ctx = useContext(VaultAutofillContext);
  if (!ctx) throw new Error('useVaultAutofill must be used inside BrowserProvider');
  return ctx;
}

const FALLBACK_EXTENSIONS_CTX: ExtensionsContextValue = {
  extensions: [],
  extensionsLoading: false,
  refreshExtensions: async () => [],
  installUnpackedExtension: async () => null,
  installArchiveExtension: async () => null,
  toggleExtension: async () => false,
  removeExtension: async () => false,
};

const FALLBACK_PROFILES_CTX: ProfilesContextValue = {
  profilesManifest: DEFAULT_PROFILES_MANIFEST,
  profiles: [],
  activeProfileId: 'default',
  activeProfile: null,
  refreshProfiles: async () => null,
  createProfile: async () => null,
  updateProfile: async () => null,
  deleteProfile: async () => false,
  switchProfile: async () => null,
};

const FALLBACK_SIDEBAR_APP_CTX: SidebarAppContextValue = {
  sidebarAppState: DEFAULT_SIDEBAR_APP_STATE,
  openSidebarApp: async () => null,
  closeSidebarApp: async () => null,
  resizeSidebarApp: async () => null,
  navigateSidebarApp: async () => null,
};

const FALLBACK_VAULT_AUTOFILL_CTX: VaultAutofillContextValue = {
  vaultCards: [],
  vaultAddresses: [],
  inlineAutofillPrompt: null,
  refreshVaultCardsAndAddresses: async () => {},
  getVaultCard: async () => null,
  saveVaultCard: async () => null,
  deleteVaultCard: async () => false,
  saveVaultAddress: async () => null,
  deleteVaultAddress: async () => false,
  triggerInlineAutofill: async () => ({ ok: false, reason: 'unavailable' }),
  dismissInlineAutofillPrompt: () => {},
};

// ---------------------------------------------------------------------------
// Backwards-Compatible Aggregated Hook (`useBrowser` & `useBrowserStore`)
// ---------------------------------------------------------------------------

export function useBrowser(): BrowserContextValue {
  const settingsCtx = useSettings();
  const telemetryCtx = useTelemetry();
  const omniboxOverlayCtx = useOmniboxOverlay();
  const overlayCtx = useOverlay();
  const tabsCtx = useTabs();
  const extensionsCtx = useContext(ExtensionsContext) ?? FALLBACK_EXTENSIONS_CTX;
  const profilesCtx = useContext(ProfilesContext) ?? FALLBACK_PROFILES_CTX;
  const sidebarAppCtx = useContext(SidebarAppContext) ?? FALLBACK_SIDEBAR_APP_CTX;
  const vaultAutofillCtx = useContext(VaultAutofillContext) ?? FALLBACK_VAULT_AUTOFILL_CTX;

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
      ...omniboxOverlayCtx,
      ...tabsCtx,
      ...extensionsCtx,
      ...profilesCtx,
      ...sidebarAppCtx,
      ...vaultAutofillCtx,
      updateSiteBoost,
      resetSiteBoost,
      closeAllOverlays,
    }),
    [
      settingsCtx,
      telemetryCtx,
      overlayCtx,
      omniboxOverlayCtx,
      tabsCtx,
      extensionsCtx,
      profilesCtx,
      sidebarAppCtx,
      vaultAutofillCtx,
      updateSiteBoost,
      resetSiteBoost,
      closeAllOverlays,
    ]
  );
}

export const useBrowserStore = useBrowser;
