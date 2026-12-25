import { createContext, useContext } from 'react';
import type React from 'react';
import { APP_VERSION, DEFAULT_TUNNEL_CONFIG } from '@shared/constants';
export { DEFAULT_TUNNEL_CONFIG };
import type {
  AppUpdateState,
  BrowserSettings,
  ProfilesManifest,
  SidebarAppState,
  Tab,
  ThemeMode,
  Workspace,
} from '@shared/types';
import type { ShieldStats, TunnelStatus } from '@shared/security-types';
import { resolveScheduledTheme } from '../utils/theme';
import type { AetherAPI } from '@shared/ipc';
import type {
  AppUpdateContextValue,
  AutofillOverlayContextValue,
  BookmarksActionsContextValue,
  BookmarksContextValue,
  BoostsContextValue,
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
  TabsCoreContextValue,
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

export function getEffectiveTabMetrics(
  tab: Pick<Tab, 'id' | 'memoryKB' | 'cpuPercent'>,
  tabMetrics?: TabMetricsMap | null
): { memoryKb: number; memoryKB: number; cpuPercent: number } {
  const live = tabMetrics?.[tab.id];
  const memoryKb = live ? live.memoryKb : tab.memoryKB;
  const cpuPercent = live ? live.cpuPercent : tab.cpuPercent;
  return { memoryKb, memoryKB: memoryKb, cpuPercent };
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
