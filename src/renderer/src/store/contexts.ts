import { createContext, use, useContext, useMemo } from 'react';
import type React from 'react';
import { APP_VERSION, DEFAULT_TUNNEL_CONFIG } from '@shared/constants';
export { DEFAULT_TUNNEL_CONFIG };
import type {
  AppUpdateState,
  BrowserSettings,
  ProfilesManifest,
  SidebarAppState,
  SplitViewState,
  Tab,
  ThemeMode,
  Workspace,
} from '@shared/types';
import type { ShieldStats, TunnelStatus } from '@shared/security-types';
import { resolveScheduledTheme } from '../utils/theme';
import {
  OverlaySelectorStoreContext,
  TabSelectorStoreContext,
  buildActiveTabSummary,
  buildHostFaviconMap,
  registerLegacySelectorFallbackContexts,
  shallowEqual,
  useOverlaySelector,
  useSplitViewSelector,
  useTabSelector,
  useWorkspaceTabCountSelector,
  useWorkspacesSelector,
  type ActiveTabMeta,
  type ActiveTabSummary,
  type HostFaviconMap,
  type OverlaySelectorState,
  type TabSelectorState,
  type WorkspaceSummary,
} from './tabSelectorStore';
export type { ActiveTabMeta, ActiveTabSummary, HostFaviconMap, WorkspaceSummary };
import type { AetherAPI } from '@shared/ipc';
import type {
  ActiveTabContextValue,
  AppUpdateContextValue,
  AutofillOverlayContextValue,
  BookmarksActionsContextValue,
  BookmarksContextValue,
  BoostsContextValue,
  CutoutVersionContextValue,
  DownloadsContextValue,
  ExtensionsContextValue,
  FindBarStateContextValue,
  FindResultContextValue,
  FocusTimerContextValue,
  FullscreenStateContextValue,
  GlanceStateContextValue,
  MetricsContextValue,
  ModalOverlayStateContextValue,
  OmniboxOverlayContextValue,
  OmniboxOverlayInternalDispatch,
  OverlayActionsContextValue,
  OverlayContextValue,
  OverlayCoreContextValue,
  OverlayInternalDispatch,
  PermissionPromptContextValue,
  PopoverStateContextValue,
  ProfilesContextValue,
  SettingsContextValue,
  SettingsCoreContextValue,
  SettingsInternalDispatch,
  ShieldStatsContextValue,
  SidebarAppContextValue,
  SidebarStateContextValue,
  SiteSecurityContextValue,
  StatusBarContextValue,
  TabsActionsContextValue,
  TabsCoreContextValue,
  TabsListContextValue,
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
export const OverlayActionsContext = createContext<OverlayActionsContextValue | null>(null);
export const PopoverStateContext = createContext<PopoverStateContextValue | null>(null);
export const FindBarStateContext = createContext<FindBarStateContextValue | null>(null);
export const SidebarStateContext = createContext<SidebarStateContextValue | null>(null);
export const GlanceStateContext = createContext<GlanceStateContextValue | null>(null);
export const ModalOverlayStateContext = createContext<ModalOverlayStateContextValue | null>(null);
export const FullscreenStateContext = createContext<FullscreenStateContextValue | null>(null);
export const OverlayContext = createContext<OverlayContextValue | null>(null);
export const OverlayDispatchContext = createContext<OverlayInternalDispatch | null>(null);

export const DownloadsContext = createContext<DownloadsContextValue | null>(null);
export const WindowStateContext = createContext<WindowStateContextValue | null>(null);
export const SiteSecurityContext = createContext<SiteSecurityContextValue | null>(null);
export const BookmarksContext = createContext<BookmarksContextValue | null>(null);
export const BookmarksActionsContext = createContext<BookmarksActionsContextValue | null>(null);
export const FindResultContext = createContext<FindResultContextValue | null>(null);
export const TranslateStatesContext = createContext<TranslateStatesContextValue | null>(null);
export type TabMetricsMap = Record<string, { memoryKb: number; cpuPercent: number }>;

export const TabsCoreContext = createContext<TabsCoreContextValue | null>(null);
export const TabsActionsContext = createContext<TabsActionsContextValue | null>(null);
export const ActiveTabContext = createContext<ActiveTabContextValue | null>(null);
export const TabsListContext = createContext<TabsListContextValue | null>(null);
export const TabsRefContext = createContext<React.RefObject<Tab[]> | null>(null);
export const TabMetricsContext = createContext<TabMetricsMap | null>(null);

export const SplitViewContext = createContext<SplitViewState | null>(null);
export const TabsHealthContext = createContext<{
  uncleanShutdown: boolean;
  bootstrapError: string | null;
} | null>(null);
export const WorkspaceSummaryContext = createContext<WorkspaceSummary | null>(null);
export const ActiveTabSummaryContext = createContext<ActiveTabSummary | null | undefined>(
  undefined
);
export const WorkspaceTabsCountContext = createContext<number | null>(null);
export const HostFaviconMapContext = createContext<HostFaviconMap | null>(null);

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

export function useOverlayActions(): OverlayActionsContextValue {
  const legacy = useContext(OverlayContext);
  const ctx = useContext(OverlayActionsContext);
  if (legacy) {
    return {
      setSidebarPanel: legacy.setSidebarPanel,
      toggleSidebarPanel: legacy.toggleSidebarPanel,
      setVerticalTabsCollapsed: legacy.setVerticalTabsCollapsed,
      setGlassDrawerOpen: legacy.setGlassDrawerOpen ?? (() => {}),
      setActivePopover: legacy.setActivePopover,
      focusOmnibox: legacy.focusOmnibox,
      setCommandPaletteOpen: legacy.setCommandPaletteOpen,
      setFindBarOpen: legacy.setFindBarOpen,
      setClearDataModalOpen: legacy.setClearDataModalOpen,
      setZenMode: legacy.setZenMode,
      setVisualSwitcherOpen: legacy.setVisualSwitcherOpen,
      setQrModalOpen: legacy.setQrModalOpen,
      setRegionCaptureOpen: legacy.setRegionCaptureOpen,
      setReaderContent: legacy.setReaderContent,
      setTabContextMenu: legacy.setTabContextMenu,
      closeAllOverlays: legacy.closeAllOverlays,
      registerDismissHandler: legacy.registerDismissHandler ?? (() => () => {}),
      invalidateCutouts: legacy.invalidateCutouts ?? (() => {}),
      openGlance: legacy.openGlance ?? (async () => {}),
      closeGlance: legacy.closeGlance ?? (async () => {}),
      promoteGlanceToTab: legacy.promoteGlanceToTab ?? (async () => {}),
      promoteGlanceToSplit: legacy.promoteGlanceToSplit ?? (async () => {}),
    };
  }
  if (ctx) return ctx;
  const core = use(OverlayCoreContext);
  if (core) {
    return {
      setSidebarPanel: core.setSidebarPanel,
      toggleSidebarPanel: core.toggleSidebarPanel,
      setVerticalTabsCollapsed: core.setVerticalTabsCollapsed,
      setGlassDrawerOpen: core.setGlassDrawerOpen ?? (() => {}),
      setActivePopover: core.setActivePopover,
      focusOmnibox: core.focusOmnibox,
      setCommandPaletteOpen: core.setCommandPaletteOpen,
      setFindBarOpen: core.setFindBarOpen,
      setClearDataModalOpen: core.setClearDataModalOpen,
      setZenMode: core.setZenMode,
      setVisualSwitcherOpen: core.setVisualSwitcherOpen,
      setQrModalOpen: core.setQrModalOpen,
      setRegionCaptureOpen: core.setRegionCaptureOpen,
      setReaderContent: core.setReaderContent,
      setTabContextMenu: core.setTabContextMenu,
      closeAllOverlays: core.closeAllOverlays,
      registerDismissHandler: core.registerDismissHandler ?? (() => () => {}),
      invalidateCutouts: core.invalidateCutouts ?? (() => {}),
      openGlance: core.openGlance ?? (async () => {}),
      closeGlance: core.closeGlance ?? (async () => {}),
      promoteGlanceToTab: core.promoteGlanceToTab ?? (async () => {}),
      promoteGlanceToSplit: core.promoteGlanceToSplit ?? (async () => {}),
    };
  }
  throw new Error('useOverlayActions must be used inside OverlayProvider');
}

const selectOverlayActivePopover = (s: OverlaySelectorState) => s.activePopover;
const selectOverlayFindBarOpen = (s: OverlaySelectorState) => s.findBarOpen;
const selectOverlaySidebarSlice = (s: OverlaySelectorState) => ({
  sidebarPanel: s.sidebarPanel,
  verticalTabsCollapsed: s.verticalTabsCollapsed,
  glassDrawerOpen: s.glassDrawerOpen,
});
const selectOverlayGlance = (s: OverlaySelectorState) => s.glance;
const selectOverlayModalState = (s: OverlaySelectorState): ModalOverlayStateContextValue => ({
  commandPaletteOpen: s.commandPaletteOpen,
  clearDataModalOpen: s.clearDataModalOpen,
  zenMode: s.zenMode,
  visualSwitcherOpen: s.visualSwitcherOpen,
  qrModalOpen: s.qrModalOpen,
  regionCaptureOpen: s.regionCaptureOpen,
  readerContent: s.readerContent,
  tabContextMenu: s.tabContextMenu,
  hasOverlay: s.hasOverlay,
});
const selectOverlayIsFullscreen = (s: OverlaySelectorState) => s.isFullscreen;

export function usePopoverState(): PopoverStateContextValue {
  const legacy = useContext(OverlayContext);
  const ctx = useContext(PopoverStateContext);
  const isStoreBound = useContext(OverlaySelectorStoreContext);
  const actions = useContext(OverlayActionsContext);
  const activePopover = useOverlaySelector(selectOverlayActivePopover);
  const storeValue = useMemo<PopoverStateContextValue | null>(
    () =>
      isStoreBound && actions
        ? { activePopover, setActivePopover: actions.setActivePopover }
        : null,
    [isStoreBound, actions, activePopover]
  );
  if (legacy) {
    return { activePopover: legacy.activePopover, setActivePopover: legacy.setActivePopover };
  }
  if (ctx) return ctx;
  if (storeValue) return storeValue;
  const core = use(OverlayCoreContext);
  if (core) {
    return { activePopover: core.activePopover, setActivePopover: core.setActivePopover };
  }
  throw new Error('usePopoverState must be used inside OverlayProvider');
}

export function useFindBarState(): FindBarStateContextValue {
  const legacy = useContext(OverlayContext);
  const ctx = useContext(FindBarStateContext);
  const isStoreBound = useContext(OverlaySelectorStoreContext);
  const actions = useContext(OverlayActionsContext);
  const findBarOpen = useOverlaySelector(selectOverlayFindBarOpen);
  const storeValue = useMemo<FindBarStateContextValue | null>(
    () =>
      isStoreBound && actions ? { findBarOpen, setFindBarOpen: actions.setFindBarOpen } : null,
    [isStoreBound, actions, findBarOpen]
  );
  if (legacy) {
    return { findBarOpen: legacy.findBarOpen, setFindBarOpen: legacy.setFindBarOpen };
  }
  if (ctx) return ctx;
  if (storeValue) return storeValue;
  const core = use(OverlayCoreContext);
  if (core) {
    return { findBarOpen: core.findBarOpen, setFindBarOpen: core.setFindBarOpen };
  }
  throw new Error('useFindBarState must be used inside OverlayProvider');
}

export function useSidebarState(): SidebarStateContextValue {
  const legacy = useContext(OverlayContext);
  const ctx = useContext(SidebarStateContext);
  const isStoreBound = useContext(OverlaySelectorStoreContext);
  const actions = useContext(OverlayActionsContext);
  const sidebarSlice = useOverlaySelector(selectOverlaySidebarSlice, shallowEqual);
  const storeValue = useMemo<SidebarStateContextValue | null>(
    () =>
      isStoreBound && actions
        ? {
            sidebarPanel: sidebarSlice.sidebarPanel,
            setSidebarPanel: actions.setSidebarPanel,
            toggleSidebarPanel: actions.toggleSidebarPanel,
            verticalTabsCollapsed: sidebarSlice.verticalTabsCollapsed,
            setVerticalTabsCollapsed: actions.setVerticalTabsCollapsed,
            glassDrawerOpen: sidebarSlice.glassDrawerOpen,
            setGlassDrawerOpen: actions.setGlassDrawerOpen,
          }
        : null,
    [isStoreBound, actions, sidebarSlice]
  );
  if (legacy) {
    return {
      sidebarPanel: legacy.sidebarPanel,
      setSidebarPanel: legacy.setSidebarPanel,
      toggleSidebarPanel: legacy.toggleSidebarPanel,
      verticalTabsCollapsed: legacy.verticalTabsCollapsed,
      setVerticalTabsCollapsed: legacy.setVerticalTabsCollapsed,
      glassDrawerOpen: Boolean(legacy.glassDrawerOpen),
      setGlassDrawerOpen: legacy.setGlassDrawerOpen ?? (() => {}),
    };
  }
  if (ctx) return ctx;
  if (storeValue) return storeValue;
  const core = use(OverlayCoreContext);
  if (core) {
    return {
      sidebarPanel: core.sidebarPanel,
      setSidebarPanel: core.setSidebarPanel,
      toggleSidebarPanel: core.toggleSidebarPanel,
      verticalTabsCollapsed: core.verticalTabsCollapsed,
      setVerticalTabsCollapsed: core.setVerticalTabsCollapsed,
      glassDrawerOpen: Boolean(core.glassDrawerOpen),
      setGlassDrawerOpen: core.setGlassDrawerOpen ?? (() => {}),
    };
  }
  throw new Error('useSidebarState must be used inside OverlayProvider');
}

export function useGlanceState(): GlanceStateContextValue {
  const legacy = useContext(OverlayContext);
  const ctx = useContext(GlanceStateContext);
  const isStoreBound = useContext(OverlaySelectorStoreContext);
  const actions = useContext(OverlayActionsContext);
  const glance = useOverlaySelector(selectOverlayGlance);
  const storeValue = useMemo<GlanceStateContextValue | null>(
    () =>
      isStoreBound && actions
        ? {
            glance,
            openGlance: actions.openGlance,
            closeGlance: actions.closeGlance,
            promoteGlanceToTab: actions.promoteGlanceToTab,
            promoteGlanceToSplit: actions.promoteGlanceToSplit,
          }
        : null,
    [isStoreBound, actions, glance]
  );
  if (legacy?.glance) {
    return {
      glance: legacy.glance,
      openGlance: legacy.openGlance ?? (async () => {}),
      closeGlance: legacy.closeGlance ?? (async () => {}),
      promoteGlanceToTab: legacy.promoteGlanceToTab ?? (async () => {}),
      promoteGlanceToSplit: legacy.promoteGlanceToSplit ?? (async () => {}),
    };
  }
  if (ctx) return ctx;
  if (storeValue) return storeValue;
  const core = use(OverlayCoreContext);
  if (core?.glance) {
    return {
      glance: core.glance,
      openGlance: core.openGlance ?? (async () => {}),
      closeGlance: core.closeGlance ?? (async () => {}),
      promoteGlanceToTab: core.promoteGlanceToTab ?? (async () => {}),
      promoteGlanceToSplit: core.promoteGlanceToSplit ?? (async () => {}),
    };
  }
  throw new Error('useGlanceState must be used inside OverlayProvider');
}

export function useModalOverlayState(): ModalOverlayStateContextValue {
  const legacy = useContext(OverlayContext);
  const ctx = useContext(ModalOverlayStateContext);
  const isStoreBound = useContext(OverlaySelectorStoreContext);
  const modalState = useOverlaySelector(selectOverlayModalState, shallowEqual);
  if (legacy) {
    return {
      commandPaletteOpen: legacy.commandPaletteOpen,
      clearDataModalOpen: legacy.clearDataModalOpen,
      zenMode: legacy.zenMode,
      visualSwitcherOpen: legacy.visualSwitcherOpen,
      qrModalOpen: legacy.qrModalOpen,
      regionCaptureOpen: legacy.regionCaptureOpen,
      readerContent: legacy.readerContent,
      tabContextMenu: legacy.tabContextMenu,
      hasOverlay: legacy.hasOverlay,
    };
  }
  if (ctx) return ctx;
  if (isStoreBound) return modalState;
  const core = use(OverlayCoreContext);
  if (core) {
    return {
      commandPaletteOpen: core.commandPaletteOpen,
      clearDataModalOpen: core.clearDataModalOpen,
      zenMode: core.zenMode,
      visualSwitcherOpen: core.visualSwitcherOpen,
      qrModalOpen: core.qrModalOpen,
      regionCaptureOpen: core.regionCaptureOpen,
      readerContent: core.readerContent,
      tabContextMenu: core.tabContextMenu,
      hasOverlay: core.hasOverlay,
    };
  }
  throw new Error('useModalOverlayState must be used inside OverlayProvider');
}

export function useFullscreenState(): FullscreenStateContextValue {
  const legacy = useContext(OverlayContext);
  const ctx = useContext(FullscreenStateContext);
  const isStoreBound = useContext(OverlaySelectorStoreContext);
  const isFullscreen = useOverlaySelector(selectOverlayIsFullscreen);
  const storeValue = useMemo<FullscreenStateContextValue>(
    () => ({ isFullscreen }),
    [isFullscreen]
  );
  if (legacy && typeof legacy.isFullscreen === 'boolean') {
    return { isFullscreen: legacy.isFullscreen };
  }
  if (ctx) return ctx;
  if (isStoreBound) return storeValue;
  const core = use(OverlayCoreContext);
  return { isFullscreen: Boolean(core?.isFullscreen) };
}

export function useSettingsDispatch(): SettingsInternalDispatch {
  const ctx = useContext(SettingsDispatchContext);
  if (!ctx) throw new Error('useSettingsDispatch must be used inside SettingsProvider');
  return ctx;
}

export function useTelemetryDispatch(): TelemetryInternalDispatch {
  const ctx = useContext(TelemetryDispatchContext);
  if (!ctx) throw new Error('useTelemetryDispatch must be used inside TelemetryProvider');
  return ctx;
}

export function useOverlayDispatch(): OverlayInternalDispatch {
  const ctx = useContext(OverlayDispatchContext);
  if (!ctx) throw new Error('useOverlayDispatch must be used inside OverlayProvider');
  return ctx;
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

export function useTabsActions(): TabsActionsContextValue {
  const ctx = useContext(TabsActionsContext);
  if (ctx) return ctx;
  const core = use(TabsCoreContext);
  if (core) {
    return {
      retryBootstrap: core.retryBootstrap ?? (() => {}),
      dismissCrashBanner: core.dismissCrashBanner,
      openInternalPage: core.openInternalPage,
      toggleReaderMode: core.toggleReaderMode,
      closeTabsToRight: core.closeTabsToRight,
    };
  }
  throw new Error('useTabsActions must be used inside TabsProvider');
}

export function useActiveTab(): ActiveTabContextValue {
  const ctx = useContext(ActiveTabContext);
  if (ctx) return ctx;
  const core = use(TabsCoreContext);
  if (core) {
    return { activeTabId: core.activeTabId, activeTab: core.activeTab };
  }
  throw new Error('useActiveTab must be used inside TabsProvider');
}

export function useTabsList(): TabsListContextValue {
  const ctx = useContext(TabsListContext);
  if (ctx) return ctx;
  const core = use(TabsCoreContext);
  if (core) {
    return {
      ready: core.ready,
      tabs: core.tabs,
      workspaceTabs: core.workspaceTabs,
      visibleTabs: core.visibleTabs ?? core.workspaceTabs,
      essentialsTabs: core.essentialsTabs ?? [],
      workspacePinnedTabs: core.workspacePinnedTabs ?? [],
      todayTabs: core.todayTabs ?? [],
      tabFolders: core.tabFolders ?? [],
      tabStripScope: core.tabStripScope ?? 'workspace',
      lockedWorkspaceIds: core.lockedWorkspaceIds ?? [],
      tabGroups: core.tabGroups,
      workspaces: core.workspaces,
      activeWorkspaceId: core.activeWorkspaceId,
      activeWorkspace: core.activeWorkspace,
      splitView: core.splitView,
      uncleanShutdown: core.uncleanShutdown,
      bootstrapError: core.bootstrapError ?? null,
    };
  }
  throw new Error('useTabsList must be used inside TabsProvider');
}

export function useTabsRef(): React.RefObject<Tab[]> {
  const ctx = useContext(TabsRefContext);
  if (!ctx) throw new Error('useTabsRef must be used inside BrowserProvider');
  return ctx;
}

const EMPTY_HOST_FAVICON_MAP: HostFaviconMap = {};

const selectTabsHealth = (s: TabSelectorState) => ({
  uncleanShutdown: s.uncleanShutdown,
  bootstrapError: s.bootstrapError,
});
const selectActiveTabSummary = (s: TabSelectorState) => s.activeTabSummary;
const selectHostFaviconMap = (s: TabSelectorState) => s.hostFaviconMap;

/** Narrow split-view-only selector that skips re-renders on tab title/loading/favicon churn. */
export function useSplitView(): SplitViewState {
  const ctx = useContext(SplitViewContext);
  const isStoreBound = useContext(TabSelectorStoreContext);
  const storeSplitView = useSplitViewSelector();
  if (ctx) return ctx;
  if (isStoreBound) return storeSplitView;
  const list = use(TabsListContext);
  if (list) return list.splitView;
  const core = use(TabsCoreContext);
  if (core) return core.splitView;
  throw new Error('useSplitView must be used inside TabsProvider');
}

/** Narrow shell health selector (crash/bootstrap status) insulated from tab list churn. */
export function useTabsHealth(): { uncleanShutdown: boolean; bootstrapError: string | null } {
  const ctx = useContext(TabsHealthContext);
  const isStoreBound = useContext(TabSelectorStoreContext);
  const storeHealth = useTabSelector(selectTabsHealth, shallowEqual);
  if (ctx) return ctx;
  if (isStoreBound) return storeHealth;
  const list = use(TabsListContext);
  if (list) {
    return {
      uncleanShutdown: list.uncleanShutdown,
      bootstrapError: list.bootstrapError,
    };
  }
  const core = use(TabsCoreContext);
  if (core) {
    return {
      uncleanShutdown: core.uncleanShutdown,
      bootstrapError: core.bootstrapError ?? null,
    };
  }
  throw new Error('useTabsHealth must be used inside TabsProvider');
}

/** Narrow workspace-only selector that skips re-renders on tab title/loading/favicon churn. */
export function useWorkspaceSummary(): WorkspaceSummary {
  const ctx = useContext(WorkspaceSummaryContext);
  const isStoreBound = useContext(TabSelectorStoreContext);
  const storeSummary = useWorkspacesSelector();
  if (ctx) return ctx;
  if (isStoreBound) return storeSummary;
  const list = use(TabsListContext);
  if (list) {
    return {
      activeWorkspaceId: list.activeWorkspaceId,
      activeWorkspace: list.activeWorkspace,
      workspaces: list.workspaces,
      lockedWorkspaceIds: list.lockedWorkspaceIds,
      tabStripScope: list.tabStripScope,
    };
  }
  const core = use(TabsCoreContext);
  if (core) {
    return {
      activeWorkspaceId: core.activeWorkspaceId,
      activeWorkspace: core.activeWorkspace,
      workspaces: core.workspaces,
      lockedWorkspaceIds: core.lockedWorkspaceIds ?? [],
      tabStripScope: core.tabStripScope ?? 'workspace',
    };
  }
  throw new Error('useWorkspaceSummary must be used inside TabsProvider');
}

/** Narrow active-tab summary selector that avoids subscribing to the full tabs array. */
export function useActiveTabSummary(): ActiveTabSummary | null {
  const ctx = useContext(ActiveTabSummaryContext);
  const isStoreBound = useContext(TabSelectorStoreContext);
  const storeSummary = useTabSelector(selectActiveTabSummary);
  if (ctx !== undefined) return ctx;
  if (isStoreBound) return storeSummary;
  const activeCtx = use(ActiveTabContext);
  if (activeCtx) return buildActiveTabSummary(activeCtx.activeTab);
  const core = use(TabsCoreContext);
  if (core) return buildActiveTabSummary(core.activeTab);
  throw new Error('useActiveTabSummary must be used inside TabsProvider');
}

/** Narrow primitive selector returning the count of tabs in the active workspace. */
export function useWorkspaceTabsCount(): number {
  const ctx = useContext(WorkspaceTabsCountContext);
  const isStoreBound = useContext(TabSelectorStoreContext);
  const storeCount = useWorkspaceTabCountSelector();
  if (ctx !== null) return ctx;
  if (isStoreBound) return storeCount;
  const list = use(TabsListContext);
  if (list) return list.workspaceTabs.length;
  const core = use(TabsCoreContext);
  if (core) return core.workspaceTabs.length;
  throw new Error('useWorkspaceTabsCount must be used inside TabsProvider');
}

/** Narrow selector returning a host-to-favicon lookup map (stable ref when unchanged). */
export function useHostFaviconMap(): HostFaviconMap {
  const ctx = useContext(HostFaviconMapContext);
  const isStoreBound = useContext(TabSelectorStoreContext);
  const storeMap = useTabSelector(selectHostFaviconMap);
  if (ctx !== null) return ctx;
  if (isStoreBound) return storeMap;
  const list = use(TabsListContext);
  if (list) return buildHostFaviconMap(list.tabs);
  const core = use(TabsCoreContext);
  if (core) return buildHostFaviconMap(core.tabs);
  return EMPTY_HOST_FAVICON_MAP;
}

/** Looks up a single tab by ID without re-rendering when unrelated tabs mutate. */
export function useTabById(tabId: string | null | undefined): Tab | null {
  const isStoreBound = useContext(TabSelectorStoreContext);
  const selected = useTabSelector((s) =>
    tabId ? (s.tabs.find((t) => t.id === tabId) ?? null) : null
  );
  if (isStoreBound) return selected;
  const list = use(TabsListContext);
  if (list) return tabId ? (list.tabs.find((t) => t.id === tabId) ?? null) : null;
  const core = use(TabsCoreContext);
  if (core) return tabId ? (core.tabs.find((t) => t.id === tabId) ?? null) : null;
  throw new Error('useTabsList must be used inside TabsProvider');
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

registerLegacySelectorFallbackContexts({
  TabsListContext,
  ActiveTabContext,
  TabsCoreContext,
  SiteSecurityContext,
  OverlayContext,
  OverlayCoreContext,
});
