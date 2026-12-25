import { lazy } from 'react';
import { logIgnoredError } from '../utils/logIgnoredError';

export const Titlebar = lazy(() =>
  import('../components/Titlebar').then((m) => ({ default: m.Titlebar }))
);
export const Toolbar = lazy(() =>
  import('../components/Toolbar').then((m) => ({ default: m.Toolbar }))
);
export const GlassDrawer = lazy(() =>
  import('../components/GlassDrawer').then((m) => ({ default: m.GlassDrawer }))
);
export const AuraCaptionBar = lazy(() =>
  import('../components/AuraCaptionBar').then((m) => ({ default: m.AuraCaptionBar }))
);
export const ZenCommandIsland = lazy(() =>
  import('../components/ZenCommandIsland').then((m) => ({ default: m.ZenCommandIsland }))
);
export const BookmarksBar = lazy(() =>
  import('../components/BookmarksBar').then((m) => ({ default: m.BookmarksBar }))
);
export const SplitViewBar = lazy(() =>
  import('../components/SplitViewBar').then((m) => ({ default: m.SplitViewBar }))
);
export const VerticalTabBar = lazy(() =>
  import('../components/VerticalTabBar').then((m) => ({ default: m.VerticalTabBar }))
);
export const MouseGestureOverlay = lazy(() =>
  import('../components/shell/MouseGestureOverlay').then((m) => ({
    default: m.MouseGestureOverlay,
  }))
);
export const InlineAutofillBanner = lazy(() =>
  import('../components/shell/InlineAutofillBanner').then((m) => ({
    default: m.InlineAutofillBanner,
  }))
);
export const ShellBanners = lazy(() =>
  import('../components/shell/ShellBanners').then((m) => ({ default: m.ShellBanners }))
);

const loadTabContextMenu = () =>
  import('../components/TabContextMenu').then((m) => ({ default: m.TabContextMenu }));
const loadTabSearchPopover = () =>
  import('../components/TabSearchPopover').then((m) => ({ default: m.TabSearchPopover }));
const loadSiteInfoPopover = () =>
  import('../components/popovers/SiteInfoPopover').then((m) => ({ default: m.SiteInfoPopover }));
const loadShieldPopover = () =>
  import('../components/popovers/ShieldPopover').then((m) => ({ default: m.ShieldPopover }));
const loadWorkspacePopover = () =>
  import('../components/popovers/WorkspacePopover').then((m) => ({ default: m.WorkspacePopover }));
const loadBrowserMenuPopover = () =>
  import('../components/popovers/BrowserMenuPopover').then((m) => ({
    default: m.BrowserMenuPopover,
  }));
const loadMediaHubPopover = () =>
  import('../components/popovers/MediaHubPopover').then((m) => ({ default: m.MediaHubPopover }));
const loadDownloadsPopover = () =>
  import('../components/popovers/DownloadsPopover').then((m) => ({ default: m.DownloadsPopover }));
const loadControlCenterPopover = () =>
  import('../components/popovers/ControlCenterPopover').then((m) => ({
    default: m.ControlCenterPopover,
  }));
const loadVisualTabSwitcher = () =>
  import('../components/VisualTabSwitcher').then((m) => ({ default: m.VisualTabSwitcher }));
const loadCommandPalette = () =>
  import('../components/CommandPalette').then((m) => ({ default: m.CommandPalette }));

const HOT_MENU_LOADERS: ReadonlyArray<() => Promise<unknown>> = [
  loadWorkspacePopover,
  loadControlCenterPopover,
  loadShieldPopover,
  loadBrowserMenuPopover,
  loadTabContextMenu,
  loadVisualTabSwitcher,
  loadDownloadsPopover,
  loadTabSearchPopover,
  loadSiteInfoPopover,
  loadCommandPalette,
  loadMediaHubPopover,
];

let hotMenusPreloaded = false;

/** Idempotently warms lazy chunks for frequently opened chrome menus and popovers during idle time. */
export function preloadHotMenus(): void {
  if (hotMenusPreloaded) return;
  hotMenusPreloaded = true;
  for (const load of HOT_MENU_LOADERS) {
    void load().catch((err) => logIgnoredError('lazyComponents.preloadHotMenus', err));
  }
}

export const TabContextMenu = lazy(loadTabContextMenu);
export const TranslatePopover = lazy(() =>
  import('../components/TranslatePopover').then((m) => ({ default: m.TranslatePopover }))
);
export const BoostPopover = lazy(() =>
  import('../components/BoostPopover').then((m) => ({ default: m.BoostPopover }))
);
export const FocusTimerPopover = lazy(() =>
  import('../components/FocusTimerPopover').then((m) => ({ default: m.FocusTimerPopover }))
);
export const TabSearchPopover = lazy(loadTabSearchPopover);
export const FindBar = lazy(() =>
  import('../components/FindBar').then((m) => ({ default: m.FindBar }))
);
export const PermissionPromptBanner = lazy(() =>
  import('../components/PermissionPromptBanner').then((m) => ({
    default: m.PermissionPromptBanner,
  }))
);
export const UpdateBanner = lazy(() =>
  import('../components/UpdateBanner').then((m) => ({ default: m.UpdateBanner }))
);
export const ReaderOverlay = lazy(() =>
  import('../components/ReaderOverlay').then((m) => ({ default: m.ReaderOverlay }))
);
export const SiteInfoPopover = lazy(loadSiteInfoPopover);
export const ShieldPopover = lazy(loadShieldPopover);
export const EcoPopover = lazy(() =>
  import('../components/popovers/EcoPopover').then((m) => ({ default: m.EcoPopover }))
);
export const TunnelPopover = lazy(() =>
  import('../components/popovers/TunnelPopover').then((m) => ({ default: m.TunnelPopover }))
);
export const WorkspacePopover = lazy(loadWorkspacePopover);
export const BrowserMenuPopover = lazy(loadBrowserMenuPopover);
export const MediaHubPopover = lazy(loadMediaHubPopover);
export const PasswordPopover = lazy(() =>
  import('../components/popovers/PasswordPopover').then((m) => ({ default: m.PasswordPopover }))
);
export const DownloadsPopover = lazy(loadDownloadsPopover);
export const ScreenshotPopover = lazy(() =>
  import('../components/popovers/ScreenshotPopover').then((m) => ({
    default: m.ScreenshotPopover,
  }))
);
export const ControlCenterPopover = lazy(loadControlCenterPopover);
export const QrCodeModal = lazy(() =>
  import('../components/QrCodeModal').then((m) => ({ default: m.QrCodeModal }))
);
export const VisualTabSwitcher = lazy(loadVisualTabSwitcher);
export const ClearDataModal = lazy(() =>
  import('../components/ClearDataModal').then((m) => ({ default: m.ClearDataModal }))
);
export const CommandPalette = lazy(loadCommandPalette);
export const RegionCaptureOverlay = lazy(() =>
  import('../components/RegionCaptureOverlay').then((m) => ({ default: m.RegionCaptureOverlay }))
);
export const OnboardingModal = lazy(() =>
  import('../components/OnboardingModal').then((m) => ({ default: m.OnboardingModal }))
);
export const GlanceOverlay = lazy(() =>
  import('../components/GlanceOverlay').then((m) => ({ default: m.GlanceOverlay }))
);
export const CheckpointModal = lazy(() =>
  import('../components/CheckpointModal').then((m) => ({ default: m.CheckpointModal }))
);
export const LockedSpaceGate = lazy(() =>
  import('../components/LockedSpaceGate').then((m) => ({ default: m.LockedSpaceGate }))
);
