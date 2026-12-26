import { lazy } from 'react';
import { AuraCaptionBar } from '../components/AuraCaptionBar';
import { BookmarksBar } from '../components/BookmarksBar';
import { Titlebar } from '../components/Titlebar';
import { Toolbar } from '../components/Toolbar';
import { VerticalTabBar } from '../components/VerticalTabBar';
import { logIgnoredError } from '../utils/logIgnoredError';

// Primary shell chrome bars are statically bundled so frame 1 paints synchronously
// with zero <Suspense fallback={null}> empty-chrome flash and zero premature setInsets reflow.
export { AuraCaptionBar, BookmarksBar, Titlebar, Toolbar, VerticalTabBar };

export const GlassDrawer = lazy(() =>
  import('../components/GlassDrawer').then((m) => ({ default: m.GlassDrawer }))
);
export const ZenCommandIsland = lazy(() =>
  import('../components/ZenCommandIsland').then((m) => ({ default: m.ZenCommandIsland }))
);
export const SplitViewBar = lazy(() =>
  import('../components/SplitViewBar').then((m) => ({ default: m.SplitViewBar }))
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

export const HOT_MENU_LOADERS: ReadonlyArray<() => Promise<unknown>> = [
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

let nextHotMenuIndex = 0;

export interface PreloadHotMenusOptions {
  /** Number of lazy chunks warmed per idle slice (default `2`). */
  batchSize?: number;
  /** Minimum delay in milliseconds between staggered idle slices (default `150`). */
  delayMs?: number;
  /** Initial delay before the first fallback slice when `requestIdleCallback` is unavailable (default `450`). */
  initialDelayMs?: number;
  /** Idle callback deadline timeout in milliseconds (default `1500`). */
  idleTimeoutMs?: number;
}

type IdleWindow = Window & {
  requestIdleCallback?: (cb: () => void, opts?: { timeout?: number }) => number;
  cancelIdleCallback?: (id: number) => void;
};

/**
 * Idempotently warms lazy chunks for frequently opened chrome menus and popovers via a
 * gently staggered `requestIdleCallback` queue (2 chunks per idle slice, 150ms spacing)
 * to eliminate post-boot main-thread parse spikes. Returns a cancel cleanup callback.
 */
export function preloadHotMenus(options: PreloadHotMenusOptions = {}): () => void {
  if (typeof window === 'undefined' || nextHotMenuIndex >= HOT_MENU_LOADERS.length) {
    return () => {};
  }
  const batchSize = Math.max(1, options.batchSize ?? 2);
  const delayMs = Math.max(0, options.delayMs ?? 150);
  const initialDelayMs = Math.max(0, options.initialDelayMs ?? 450);
  const idleTimeoutMs = Math.max(100, options.idleTimeoutMs ?? 1500);
  const win = window as IdleWindow;

  let cancelled = false;
  let timerId: number | null = null;
  let idleId: number | null = null;

  const scheduleIdleSlice = (fallbackDelay: number) => {
    if (cancelled || nextHotMenuIndex >= HOT_MENU_LOADERS.length) return;
    if (typeof win.requestIdleCallback === 'function') {
      idleId = win.requestIdleCallback(runSlice, { timeout: idleTimeoutMs });
    } else {
      timerId = window.setTimeout(runSlice, fallbackDelay);
    }
  };

  const runSlice = () => {
    idleId = null;
    timerId = null;
    if (cancelled || nextHotMenuIndex >= HOT_MENU_LOADERS.length) return;

    const end = Math.min(HOT_MENU_LOADERS.length, nextHotMenuIndex + batchSize);
    for (let i = nextHotMenuIndex; i < end; i += 1) {
      const loader = HOT_MENU_LOADERS[i];
      if (loader) {
        void loader().catch((err) => logIgnoredError('lazyComponents.preloadHotMenus', err));
      }
    }
    nextHotMenuIndex = end;

    if (!cancelled && nextHotMenuIndex < HOT_MENU_LOADERS.length) {
      timerId = window.setTimeout(() => {
        timerId = null;
        scheduleIdleSlice(0);
      }, delayMs);
    }
  };

  scheduleIdleSlice(initialDelayMs);

  return () => {
    cancelled = true;
    if (timerId !== null) {
      window.clearTimeout(timerId);
      timerId = null;
    }
    if (idleId !== null) {
      win.cancelIdleCallback?.(idleId);
      idleId = null;
    }
  };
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
