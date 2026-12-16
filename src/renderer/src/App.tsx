import React, { Suspense, lazy, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { AlertTriangle, CreditCard, KeyRound, Lock, MapPin, RotateCcw, X } from 'lucide-react';
import {
  BOOKMARKS_BAR_FOLDER_ID,
  INTERNAL_NEW_TAB_URL,
  MAX_ZOOM_FACTOR,
  MIN_ZOOM_FACTOR,
} from '@shared/constants';
import {
  eventToKeyCombo,
  resolveEffectiveShortcuts,
  type ShortcutActionId,
} from '@shared/shortcuts';
import {
  BrowserProvider,
  useApi,
  useAppUpdate,
  useAutofillOverlay,
  useBookmarksActions,
  useCutoutVersion,
  useOmniboxOverlay,
  useOmniboxOverlayDispatch,
  useOverlayCore,
  usePermissionPrompt,
  useSettingsCore,
  useSidebarApp,
  useStatusBar,
  useTabsCore,
  useTabsRef,
  useToast,
  useTunnel,
  useVaultAutofill,
  useWindowState,
} from './store/useBrowserStore';
import { hasActiveFocusTrap } from './hooks/useFocusTrap';
import { I18nProvider, useI18n } from './i18n';
import { ErrorBoundary } from './components/ErrorBoundary';
import { Titlebar } from './components/Titlebar';
import { Toolbar } from './components/Toolbar';
import { UnifiedIslandBar } from './components/UnifiedIslandBar';
import { GlassDrawer } from './components/GlassDrawer';
import { AuraCaptionBar } from './components/AuraCaptionBar';
import { ZenCommandIsland } from './components/ZenCommandIsland';
import { BookmarksBar } from './components/BookmarksBar';
import { SplitViewBar } from './components/SplitViewBar';
import { VerticalTabBar } from './components/VerticalTabBar';
import { Sidebar } from './components/Sidebar';
import { ToastContainer } from './components/ToastContainer';
import { InternalPageRouter } from './components/pages/InternalPageRouter';
import type { ChromeLayoutInsets, OverlayCutoutRect } from '@shared/types';
import { isInternalUrl } from './utils/format';

const TabContextMenu = lazy(() =>
  import('./components/TabContextMenu').then((m) => ({ default: m.TabContextMenu }))
);
const TranslatePopover = lazy(() =>
  import('./components/TranslatePopover').then((m) => ({ default: m.TranslatePopover }))
);
const BoostPopover = lazy(() =>
  import('./components/BoostPopover').then((m) => ({ default: m.BoostPopover }))
);
const FocusTimerPopover = lazy(() =>
  import('./components/FocusTimerPopover').then((m) => ({ default: m.FocusTimerPopover }))
);
const TabSearchPopover = lazy(() =>
  import('./components/TabSearchPopover').then((m) => ({ default: m.TabSearchPopover }))
);
const FindBar = lazy(() =>
  import('./components/FindBar').then((m) => ({ default: m.FindBar }))
);
const PermissionPromptBanner = lazy(() =>
  import('./components/PermissionPromptBanner').then((m) => ({
    default: m.PermissionPromptBanner,
  }))
);
const UpdateBanner = lazy(() =>
  import('./components/UpdateBanner').then((m) => ({ default: m.UpdateBanner }))
);
const ReaderOverlay = lazy(() =>
  import('./components/ReaderOverlay').then((m) => ({ default: m.ReaderOverlay }))
);
const SiteInfoPopover = lazy(() =>
  import('./components/popovers/SiteInfoPopover').then((m) => ({ default: m.SiteInfoPopover }))
);
const ShieldPopover = lazy(() =>
  import('./components/popovers/ShieldPopover').then((m) => ({ default: m.ShieldPopover }))
);
const EcoPopover = lazy(() =>
  import('./components/popovers/EcoPopover').then((m) => ({ default: m.EcoPopover }))
);
const TunnelPopover = lazy(() =>
  import('./components/popovers/TunnelPopover').then((m) => ({ default: m.TunnelPopover }))
);
const WorkspacePopover = lazy(() =>
  import('./components/popovers/WorkspacePopover').then((m) => ({ default: m.WorkspacePopover }))
);
const BrowserMenuPopover = lazy(() =>
  import('./components/popovers/BrowserMenuPopover').then((m) => ({
    default: m.BrowserMenuPopover,
  }))
);
const MediaHubPopover = lazy(() =>
  import('./components/popovers/MediaHubPopover').then((m) => ({ default: m.MediaHubPopover }))
);
const PasswordPopover = lazy(() =>
  import('./components/popovers/PasswordPopover').then((m) => ({ default: m.PasswordPopover }))
);
const DownloadsPopover = lazy(() =>
  import('./components/popovers/DownloadsPopover').then((m) => ({ default: m.DownloadsPopover }))
);
const ScreenshotPopover = lazy(() =>
  import('./components/popovers/ScreenshotPopover').then((m) => ({
    default: m.ScreenshotPopover,
  }))
);
const ControlCenterPopover = lazy(() =>
  import('./components/popovers/ControlCenterPopover').then((m) => ({
    default: m.ControlCenterPopover,
  }))
);
const QrCodeModal = lazy(() =>
  import('./components/QrCodeModal').then((m) => ({ default: m.QrCodeModal }))
);
const VisualTabSwitcher = lazy(() =>
  import('./components/VisualTabSwitcher').then((m) => ({ default: m.VisualTabSwitcher }))
);
const ClearDataModal = lazy(() =>
  import('./components/ClearDataModal').then((m) => ({ default: m.ClearDataModal }))
);
const CommandPalette = lazy(() =>
  import('./components/CommandPalette').then((m) => ({ default: m.CommandPalette }))
);
const RegionCaptureOverlay = lazy(() =>
  import('./components/RegionCaptureOverlay').then((m) => ({ default: m.RegionCaptureOverlay }))
);
const OnboardingModal = lazy(() =>
  import('./components/OnboardingModal').then((m) => ({ default: m.OnboardingModal }))
);

/** Isolated StatusBar pill so link-hover updates never re-render the browser shell. */
const StatusBarPill: React.FC = React.memo(() => {
  const { statusBarText } = useStatusBar();
  if (!statusBarText) return null;
  return (
    <div
      data-aether-cutout="true"
      data-aether-cutout-persistent="true"
      className="fixed bottom-1.5 left-1.5 z-40 max-w-[60vw] px-2.5 py-0.5 rounded-md bg-chrome-surface border border-chrome text-[11px] text-chrome-muted truncate pointer-events-none shadow-sm"
    >
      {statusBarText}
    </div>
  );
});
StatusBarPill.displayName = 'StatusBarPill';

/** Isolated Tor-connection reload watcher so tunnel status ticks never re-render BrowserShell. */
const TorConnectReloader: React.FC = React.memo(() => {
  const api = useApi();
  const { tunnelStatus } = useTunnel();
  const { activeTab } = useTabsCore();
  const activeTabRef = useRef(activeTab);
  activeTabRef.current = activeTab;
  const prevTunnelStateRef = useRef(tunnelStatus.state);

  useEffect(() => {
    const prev = prevTunnelStateRef.current;
    prevTunnelStateRef.current = tunnelStatus.state;
    const currentTab = activeTabRef.current;
    if (
      prev === 'connecting' &&
      tunnelStatus.state === 'connected' &&
      tunnelStatus.mode === 'tor' &&
      currentTab &&
      !isInternalUrl(currentTab.url)
    ) {
      api.tabs.reload(currentTab.id, true).catch(() => {});
    }
  }, [api, tunnelStatus.state, tunnelStatus.mode]);

  return null;
});
TorConnectReloader.displayName = 'TorConnectReloader';

/** Isolated autofill toast watcher so vault autofill ticks never re-render BrowserShell. */
const AutofillToastWatcher: React.FC = React.memo(() => {
  const { autofillState } = useAutofillOverlay();
  const { showToast } = useToast();
  const { t } = useI18n();
  const lastAutofillStateRef = useRef<typeof autofillState>(null);

  useEffect(() => {
    if (autofillState && autofillState !== lastAutofillStateRef.current) {
      lastAutofillStateRef.current = autofillState;
      if (autofillState.autoFilled) {
        showToast(t('vault.autofilledToast'), 'shield');
      }
    }
  }, [autofillState, showToast, t]);

  return null;
});
AutofillToastWatcher.displayName = 'AutofillToastWatcher';

/** Isolated app-update banner slot so download progress ticks never re-render BrowserShell. */
const UpdateBannerRegion: React.FC<{ isFullScreen: boolean }> = React.memo(({ isFullScreen }) => {
  const { updateState, bannerDismissed } = useAppUpdate();
  const showUpdateBanner =
    !bannerDismissed &&
    (updateState.status === 'available' ||
      updateState.status === 'downloading' ||
      updateState.status === 'ready' ||
      updateState.status === 'error');
  useEffect(() => {
    if (typeof window !== 'undefined') {
      window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
    }
  }, [isFullScreen, showUpdateBanner]);

  return <>{!isFullScreen && showUpdateBanner && <UpdateBanner />}</>;
});
UpdateBannerRegion.displayName = 'UpdateBannerRegion';

/** Isolated permission prompt slot so prompt queue changes never re-render BrowserShell. */
const PermissionPromptRegion: React.FC<{ isFullScreen: boolean }> = React.memo(
  ({ isFullScreen }) => {
    const { currentPrompt } = usePermissionPrompt();
    if (isFullScreen || !currentPrompt) return null;
    return <PermissionPromptBanner />;
  }
);
PermissionPromptRegion.displayName = 'PermissionPromptRegion';

/** Isolated inline autofill pill/banner so vault card/address/login requests never re-render BrowserShell. */
const InlineAutofillBanner: React.FC<{ isFullScreen: boolean }> = React.memo(({ isFullScreen }) => {
  const {
    inlineAutofillPrompt,
    vaultCards,
    vaultAddresses,
    triggerInlineAutofill,
    dismissInlineAutofillPrompt,
  } = useVaultAutofill();
  const { activeTabId, openInternalPage } = useTabsCore();
  const { showToast } = useToast();
  const { t } = useI18n();

  if (isFullScreen || !inlineAutofillPrompt) return null;

  const targetTabId = inlineAutofillPrompt.tabId || activeTabId || undefined;
  const kind = inlineAutofillPrompt.kind;
  const KindIcon = kind === 'card' ? CreditCard : kind === 'address' ? MapPin : KeyRound;

  const handleFill = async (itemId?: string) => {
    const res = await triggerInlineAutofill({
      tabId: targetTabId,
      kind,
      itemId,
    });
    if (res.ok) {
      showToast(t('vault.autofilledToast'), 'shield');
    } else {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const renderUnlockedActions = () => {
    if (kind === 'card') {
      const cards = (inlineAutofillPrompt.cards ?? vaultCards).slice(0, 3);
      if (cards.length > 0) {
        return cards.map((card) => (
          <button
            key={card.id}
            type="button"
            onClick={() => void handleFill(card.id)}
            className="aether-btn-primary px-2.5 py-1 text-[11px] shrink-0"
          >
            <CreditCard className="w-3 h-3" />
            <span>
              {card.label || card.brand} •••• {card.last4}
            </span>
          </button>
        ));
      }
      return (
        <button
          type="button"
          onClick={() => void handleFill()}
          className="aether-btn-primary px-2.5 py-1 text-[11px] shrink-0"
        >
          <CreditCard className="w-3 h-3" />
          <span>{t('vault.inlineFillCard')}</span>
        </button>
      );
    }

    if (kind === 'address') {
      const addresses = (inlineAutofillPrompt.addresses ?? vaultAddresses).slice(0, 3);
      if (addresses.length > 0) {
        return addresses.map((addr) => (
          <button
            key={addr.id}
            type="button"
            onClick={() => void handleFill(addr.id)}
            className="aether-btn-primary px-2.5 py-1 text-[11px] shrink-0"
          >
            <MapPin className="w-3 h-3" />
            <span>{addr.label || addr.fullName}</span>
          </button>
        ));
      }
      return (
        <button
          type="button"
          onClick={() => void handleFill()}
          className="aether-btn-primary px-2.5 py-1 text-[11px] shrink-0"
        >
          <MapPin className="w-3 h-3" />
          <span>{t('vault.inlineFillAddress')}</span>
        </button>
      );
    }

    const entries = (inlineAutofillPrompt.entries ?? []).slice(0, 3);
    if (entries.length > 0) {
      return entries.map((entry) => (
        <button
          key={entry.id}
          type="button"
          onClick={() => void handleFill(entry.id)}
          className="aether-btn-primary px-2.5 py-1 text-[11px] shrink-0"
        >
          <KeyRound className="w-3 h-3" />
          <span>{entry.username || entry.title}</span>
        </button>
      ));
    }
    return (
      <button
        type="button"
        onClick={() => void handleFill()}
        className="aether-btn-primary px-2.5 py-1 text-[11px] shrink-0"
      >
        <KeyRound className="w-3 h-3" />
        <span>{t('vault.inlineFillLogin')}</span>
      </button>
    );
  };

  return (
    <div
      role="region"
      aria-label={t('vault.inlineTitle')}
      data-aether-cutout="true"
      data-cutout-interactive="true"
      className="aether-pop-in surface-popover fixed bottom-3 left-1/2 -translate-x-1/2 z-40 max-w-[92vw] flex items-center gap-2.5 px-3 py-2 rounded-2xl bg-chrome-surface border border-chrome-strong text-[12px] text-chrome"
    >
      <span className="w-7 h-7 rounded-lg bg-accent-soft text-accent flex items-center justify-center shrink-0">
        {inlineAutofillPrompt.locked ? (
          <Lock className="w-3.5 h-3.5" />
        ) : (
          <KindIcon className="w-3.5 h-3.5" />
        )}
      </span>

      <div className="min-w-0">
        <div className="text-[11.5px] font-semibold text-chrome truncate">
          {t('vault.inlineTitle')}
        </div>
        <div className="text-[10.5px] text-chrome-muted truncate">
          {inlineAutofillPrompt.locked ? t('vault.inlineLocked') : inlineAutofillPrompt.origin}
        </div>
      </div>

      <div className="flex items-center gap-1.5 shrink-0 flex-wrap">
        {inlineAutofillPrompt.locked ? (
          <button
            type="button"
            onClick={() => {
              dismissInlineAutofillPrompt();
              void openInternalPage('vault');
            }}
            className="aether-btn-primary px-2.5 py-1 text-[11px]"
          >
            <Lock className="w-3 h-3" />
            <span>{t('vault.unlockBtn')}</span>
          </button>
        ) : (
          renderUnlockedActions()
        )}
      </div>

      <button
        type="button"
        aria-label={t('common.close')}
        title={t('common.close')}
        onClick={dismissInlineAutofillPrompt}
        className="btn-ghost w-6 h-6 shrink-0"
      >
        <X className="w-3.5 h-3.5" />
      </button>
    </div>
  );
});
InlineAutofillBanner.displayName = 'InlineAutofillBanner';

/** Isolated telemetry toggle watcher so perf panel checks stay out of BrowserShell. */
const PerfTelemetryWatcher: React.FC<{ isFullScreen: boolean }> = React.memo(({ isFullScreen }) => {
  const api = useApi();
  const { activeTab } = useTabsCore();
  const { activePopover, sidebarPanel, glassDrawerOpen = false } = useOverlayCore();
  const isPerfOpen =
    Boolean(activeTab?.url?.toLowerCase().startsWith('aether://performance')) ||
    activePopover === 'eco' ||
    activePopover === 'control-center' ||
    sidebarPanel === 'performance' ||
    (glassDrawerOpen && !isFullScreen);

  useEffect(() => {
    api.performance.setTelemetryActive(isPerfOpen).catch(() => {});
  }, [api, isPerfOpen]);

  return null;
});
PerfTelemetryWatcher.displayName = 'PerfTelemetryWatcher';

/** Isolated banners region (bootstrap error, unresponsive tab, crash recovery). */
const ShellBanners: React.FC<{ edgeToEdge: boolean }> = React.memo(({ edgeToEdge }) => {
  const api = useApi();
  const { tabs, activeTab, uncleanShutdown, bootstrapError, retryBootstrap, dismissCrashBanner } =
    useTabsCore();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [unresponsiveTabIds, setUnresponsiveTabIds] = useState<string[]>([]);

  useEffect(() => {
    return api.on.tabUnresponsive((payload) => {
      if (!payload?.tabId) return;
      setUnresponsiveTabIds((prev) => {
        if (payload.unresponsive === false) {
          return prev.includes(payload.tabId)
            ? prev.filter((id) => id !== payload.tabId)
            : prev;
        }
        return prev.includes(payload.tabId) ? prev : [...prev, payload.tabId];
      });
    });
  }, [api]);

  useEffect(() => {
    setUnresponsiveTabIds((prev) => {
      if (prev.length === 0) return prev;
      const openIds = new Set(tabs.map((tab) => tab.id));
      const next = prev.filter((id) => openIds.has(id));
      return next.length === prev.length ? prev : next;
    });
  }, [tabs]);

  const showHungTabBanner = Boolean(
    !edgeToEdge && activeTab && unresponsiveTabIds.includes(activeTab.id)
  );
  const showCrashBanner = Boolean(!edgeToEdge && uncleanShutdown);
  const showBootstrapBanner = Boolean(bootstrapError);

  useEffect(() => {
    if (typeof window !== 'undefined') {
      window.dispatchEvent(new CustomEvent('aether:sync-insets'));
    }
  }, [showBootstrapBanner, showHungTabBanner, showCrashBanner]);

  const handleRestoreCrash = async () => {
    try {
      const res = await api.sessions.restoreCrash();
      showToast(t('crash.restoredToast', { count: res.restoredCount ?? 0 }), 'success');
    } catch {
      showToast(t('crash.title'), 'error');
    } finally {
      dismissCrashBanner();
    }
  };

  const handleWaitHungTab = (tabId: string) => {
    setUnresponsiveTabIds((prev) => prev.filter((id) => id !== tabId));
  };

  const handleKillHungTab = async (tabId: string) => {
    setUnresponsiveTabIds((prev) => prev.filter((id) => id !== tabId));
    try {
      await api.performance.killTab(tabId);
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  return (
    <>
      {bootstrapError && (
        <div
          role="alert"
          className="flex items-center justify-between gap-3 px-3 py-1.5 text-[var(--aether-danger-fg)] bg-[var(--aether-danger-bg)] border-t border-rose-500/35 text-[12px] shrink-0"
        >
          <div className="flex items-center gap-2 min-w-0">
            <AlertTriangle className="w-4 h-4 text-[var(--aether-danger-fg)] shrink-0" />
            <span className="font-semibold text-[var(--aether-danger-fg)] truncate">
              {t('bootstrap.errorTitle')}
            </span>
            <span className="hidden md:inline text-chrome-muted truncate">{bootstrapError}</span>
          </div>
          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={() => retryBootstrap?.()}
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[11px] font-semibold hover:opacity-90"
            >
              <RotateCcw className="w-3 h-3" />
              {t('bootstrap.retry')}
            </button>
          </div>
        </div>
      )}

      {showHungTabBanner && activeTab && (
        <div
          role="alert"
          className="flex items-center justify-between gap-3 px-3 py-1.5 text-[var(--aether-warning-fg)] bg-[var(--aether-warning-bg)] border-t border-amber-500/35 text-[12px] shrink-0"
        >
          <div className="flex items-center gap-2 min-w-0">
            <AlertTriangle className="w-4 h-4 text-[var(--aether-warning-fg)] shrink-0" />
            <span className="font-semibold text-[var(--aether-warning-fg)] truncate">
              {t('tabs.unresponsiveTitle')}
            </span>
            <span className="hidden md:inline text-chrome-muted truncate">
              {t('tabs.unresponsiveDesc', { title: activeTab.title || activeTab.url })}
            </span>
          </div>
          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={() => handleWaitHungTab(activeTab.id)}
              className="px-2.5 py-1 rounded-lg bg-chrome-surface border border-chrome text-chrome text-[11px] font-medium hover:bg-chrome-hover"
            >
              {t('tabs.unresponsiveWait')}
            </button>
            <button
              type="button"
              onClick={() => void handleKillHungTab(activeTab.id)}
              className="px-2.5 py-1 rounded-lg bg-rose-600 text-white text-[11px] font-semibold hover:opacity-90"
            >
              {t('tabs.unresponsiveKill')}
            </button>
          </div>
        </div>
      )}

      {showCrashBanner && (
        <div className="flex items-center justify-between gap-3 px-3 py-1.5 text-[var(--aether-warning-fg)] bg-[var(--aether-warning-bg)] border-t border-amber-500/35 text-[12px] shrink-0">
          <div className="flex items-center gap-2 min-w-0">
            <AlertTriangle className="w-4 h-4 text-[var(--aether-warning-fg)] shrink-0" />
            <span className="font-semibold text-[var(--aether-warning-fg)] truncate">
              {t('crash.title')}
            </span>
            <span className="hidden md:inline text-chrome-muted truncate">{t('crash.desc')}</span>
          </div>
          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={handleRestoreCrash}
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[11px] font-semibold hover:opacity-90"
            >
              <RotateCcw className="w-3 h-3" />
              {t('crash.restoreBtn')}
            </button>
            <button
              type="button"
              onClick={dismissCrashBanner}
              aria-label={t('crash.dismissBtn')}
              className="p-1 rounded-lg text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>
      )}
    </>
  );
});
ShellBanners.displayName = 'ShellBanners';

/** Isolated mouse-gesture controller & HUD so gesture moves never re-render BrowserShell. */
const MouseGestureOverlay: React.FC<{ isFullScreen: boolean }> = React.memo(({ isFullScreen }) => {
  const { settings } = useSettingsCore();
  const { t } = useI18n();
  const tRef = useRef(t);
  tRef.current = t;
  const [gestureHud, setGestureHud] = useState<string | null>(null);
  const gestureRef = useRef<{
    active: boolean;
    startX: number;
    startY: number;
    seq: string;
    suppressContext: boolean;
  }>({ active: false, startX: 0, startY: 0, seq: '', suppressContext: false });

  useEffect(() => {
    if (!settings.mouseGesturesEnabled) {
      setGestureHud(null);
      return;
    }

    const THRESHOLD = 48;
    let suppressResetTimer: ReturnType<typeof setTimeout> | null = null;
    const clearSuppressTimer = () => {
      if (suppressResetTimer !== null) {
        clearTimeout(suppressResetTimer);
        suppressResetTimer = null;
      }
    };
    const labelForSeq = (seq: string): string | null => {
      if (seq === 'L') return tRef.current('gestures.back');
      if (seq === 'R') return tRef.current('gestures.forward');
      if (seq === 'U') return tRef.current('gestures.newTab');
      if (seq === 'DR') return tRef.current('gestures.closeTab');
      return null;
    };

    const resetGesture = () => {
      clearSuppressTimer();
      const g = gestureRef.current;
      if (!g.active && !g.suppressContext && !g.seq) return;
      g.active = false;
      g.seq = '';
      g.suppressContext = false;
      setGestureHud(null);
    };

    const isEditableEventTarget = (target: EventTarget | null): boolean => {
      if (!target || typeof (target as HTMLElement).tagName !== 'string') return false;
      const el = target as HTMLElement;
      if (
        el.tagName === 'INPUT' ||
        el.tagName === 'TEXTAREA' ||
        el.tagName === 'SELECT' ||
        el.isContentEditable
      ) {
        return true;
      }
      const ce = el.getAttribute?.('contenteditable');
      if (ce !== null && ce !== 'false') return true;
      return Boolean(
        el.closest?.('input, textarea, select, [contenteditable=""], [contenteditable="true"]')
      );
    };

    const onMouseDown = (e: MouseEvent) => {
      if (e.button !== 2) return;
      if (isEditableEventTarget(e.target)) return;
      clearSuppressTimer();
      gestureRef.current = {
        active: true,
        startX: e.clientX,
        startY: e.clientY,
        seq: '',
        suppressContext: false,
      };
    };

    const onMouseMove = (e: MouseEvent) => {
      const g = gestureRef.current;
      if (!g.active) return;
      if ((e.buttons & 2) !== 2) {
        resetGesture();
        return;
      }
      const dx = e.clientX - g.startX;
      const dy = e.clientY - g.startY;
      if (Math.hypot(dx, dy) < THRESHOLD) return;

      const dir =
        Math.abs(dx) >= Math.abs(dy) ? (dx > 0 ? 'R' : 'L') : dy > 0 ? 'D' : 'U';
      if (!g.seq.endsWith(dir) && g.seq.length < 2) {
        g.seq += dir;
        g.suppressContext = true;
      }
      g.startX = e.clientX;
      g.startY = e.clientY;
      const lbl = labelForSeq(g.seq);
      setGestureHud(lbl ?? g.seq);
    };

    const dispatchAction = (shortcutId: string) => {
      window.dispatchEvent(new CustomEvent('aether:run-shortcut', { detail: shortcutId }));
    };

    const onMouseUp = (e: MouseEvent) => {
      if (e.button !== 2) return;
      const g = gestureRef.current;
      if (!g.active) return;
      g.active = false;
      const seq = g.seq;
      g.seq = '';
      setGestureHud(null);

      if (g.suppressContext) {
        clearSuppressTimer();
        suppressResetTimer = setTimeout(() => {
          gestureRef.current.suppressContext = false;
          suppressResetTimer = null;
        }, 250);
      }

      if (seq === 'L') dispatchAction('nav.back');
      else if (seq === 'R') dispatchAction('nav.forward');
      else if (seq === 'U') dispatchAction('tab.new');
      else if (seq === 'DR') dispatchAction('tab.close');
    };

    const onContextMenu = (e: MouseEvent) => {
      if (gestureRef.current.suppressContext) {
        e.preventDefault();
        clearSuppressTimer();
        gestureRef.current.suppressContext = false;
      }
    };

    window.addEventListener('mousedown', onMouseDown);
    window.addEventListener('mousemove', onMouseMove);
    window.addEventListener('mouseup', onMouseUp);
    window.addEventListener('contextmenu', onContextMenu);
    window.addEventListener('blur', resetGesture);
    window.addEventListener('pointercancel', resetGesture);
    return () => {
      window.removeEventListener('mousedown', onMouseDown);
      window.removeEventListener('mousemove', onMouseMove);
      window.removeEventListener('mouseup', onMouseUp);
      window.removeEventListener('contextmenu', onContextMenu);
      window.removeEventListener('blur', resetGesture);
      window.removeEventListener('pointercancel', resetGesture);
      resetGesture();
    };
  }, [settings.mouseGesturesEnabled]);

  if (isFullScreen || !gestureHud) return null;
  return (
    <div
      data-aether-cutout="true"
      className="surface-popover fixed top-1/2 left-1/2 -translate-x-1/2 -translate-y-1/2 z-50 px-4 py-2 rounded-2xl bg-chrome-surface border border-accent text-[13px] font-semibold text-chrome pointer-events-none"
    >
      {gestureHud}
    </div>
  );
});
MouseGestureOverlay.displayName = 'MouseGestureOverlay';

/** Isolated shortcut & keydown dispatcher using TabsRefContext and BookmarksActionsContext. */
const ShellShortcutController: React.FC = React.memo(() => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { windowState } = useWindowState();
  const {
    activeTabId,
    workspaces,
    activeWorkspaceId,
    splitView,
    toggleReaderMode,
    openInternalPage,
  } = useTabsCore();
  const tabsRef = useTabsRef();
  const { refreshBookmarks } = useBookmarksActions();
  const refreshBookmarksRef = useRef(refreshBookmarks);
  refreshBookmarksRef.current = refreshBookmarks;
  const { omniboxDropdownOpenRef } = useOmniboxOverlayDispatch();
  const {
    sidebarPanel,
    setSidebarPanel,
    glassDrawerOpen = false,
    setGlassDrawerOpen,
    activePopover,
    commandPaletteOpen,
    findBarOpen,
    clearDataModalOpen,
    zenMode,
    setZenMode,
    visualSwitcherOpen,
    setVisualSwitcherOpen,
    qrModalOpen,
    regionCaptureOpen,
    readerContent,
    tabContextMenu,
    focusOmnibox,
    setActivePopover,
    setCommandPaletteOpen,
    setFindBarOpen,
    setClearDataModalOpen,
    closeAllOverlays,
  } = useOverlayCore();
  const { showToast } = useToast();
  const { currentPrompt, respondPermissionPrompt } = usePermissionPrompt();
  const { sidebarAppState, closeSidebarApp } = useSidebarApp();
  const { t } = useI18n();

  const findBarOpenRef = useRef(findBarOpen);
  findBarOpenRef.current = findBarOpen;
  const tRef = useRef(t);
  tRef.current = t;

  const hasStaticOverlay =
    activePopover !== 'none' ||
    commandPaletteOpen ||
    findBarOpen ||
    clearDataModalOpen ||
    visualSwitcherOpen ||
    qrModalOpen ||
    regionCaptureOpen ||
    glassDrawerOpen ||
    readerContent !== null ||
    tabContextMenu !== null;

  const rawChromeStyle = settings.chromeStyle ?? 'island';
  const effectiveChromeStyle =
    settings.tabLayout === 'horizontal' && rawChromeStyle === 'spatial'
      ? 'island'
      : rawChromeStyle;

  const shellStateRef = useRef({
    activeTabId,
    workspaces,
    activeWorkspaceId,
    splitViewEnabled: splitView.enabled,
    tabLayout: settings.tabLayout,
    chromeStyle: effectiveChromeStyle,
    showBookmarksBar: settings.showBookmarksBar,
    homepageUrl: settings.homepageUrl,
    isFullScreen: windowState.isFullScreen,
    hasStaticOverlay,
    glassDrawerOpen,
    sidebarPanel,
    sidebarAppOpen: Boolean(sidebarAppState.open),
    zenMode,
    visualSwitcherOpen,
    currentPrompt,
  });
  shellStateRef.current = {
    activeTabId,
    workspaces,
    activeWorkspaceId,
    splitViewEnabled: splitView.enabled,
    tabLayout: settings.tabLayout,
    chromeStyle: effectiveChromeStyle,
    showBookmarksBar: settings.showBookmarksBar,
    homepageUrl: settings.homepageUrl,
    isFullScreen: windowState.isFullScreen,
    hasStaticOverlay,
    glassDrawerOpen,
    sidebarPanel,
    sidebarAppOpen: Boolean(sidebarAppState.open),
    zenMode,
    visualSwitcherOpen,
    currentPrompt,
  };

  const runShortcut = useCallback(
    async (shortcutId: string) => {
      const s = shellStateRef.current;
      const tr = tRef.current;
      const allTabs = tabsRef.current ?? [];
      const currentWorkspaceTabs = allTabs.filter(
        (tab) => tab.workspaceId === s.activeWorkspaceId
      );
      const currentActiveTab =
        allTabs.find(
          (tab) => tab.id === s.activeTabId && tab.workspaceId === s.activeWorkspaceId
        ) ?? null;

      try {
        if (shortcutId.startsWith('workspace.select-')) {
          const idx = Number(shortcutId.slice('workspace.select-'.length)) - 1;
          const targetWs = s.workspaces[idx];
          if (targetWs && targetWs.id !== s.activeWorkspaceId) {
            await api.workspaces.switch(targetWs.id);
          }
          return;
        }
        if (shortcutId.startsWith('tab.select-') || shortcutId.startsWith('tab.index.')) {
          const prefix = shortcutId.startsWith('tab.select-') ? 'tab.select-' : 'tab.index.';
          const n = Number(shortcutId.slice(prefix.length));
          if (n >= 1 && n <= 9) {
            const target =
              n === 9
                ? currentWorkspaceTabs[currentWorkspaceTabs.length - 1]
                : currentWorkspaceTabs[n - 1];
            if (target) await api.tabs.activate(target.id);
          }
          return;
        }

        // Prevent floating overlays/popovers/modals/find-bar/sidebar from opening behind fullscreen WebView2
        if (
          s.isFullScreen &&
          (shortcutId === 'view.commandPalette' ||
            shortcutId === 'privacy.clear-data' ||
            shortcutId === 'tab.visual-switcher' ||
            shortcutId === 'privacy.shieldPanel' ||
            shortcutId === 'security.shieldPopover' ||
            shortcutId === 'tab.search' ||
            shortcutId === 'tools.screenshot' ||
            shortcutId === 'view.sidebar' ||
            shortcutId === 'tools.findInPage' ||
            shortcutId === 'tools.findNext' ||
            shortcutId === 'tools.findPrev')
        ) {
          return;
        }

        switch (shortcutId) {
          case 'tab.new':
            await api.tabs.create({ activate: true });
            focusOmnibox();
            break;
          case 'tab.close':
            if (currentActiveTab && !currentActiveTab.isPinned) {
              await api.tabs.close(currentActiveTab.id);
            }
            break;
          case 'tab.reopen': {
            const restored = await api.tabs.reopenClosed();
            if (restored) {
              showToast(`${tr('tabs.reopenClosed')}: ${restored.title || restored.url}`, 'info');
            }
            break;
          }
          case 'tab.next': {
            if (currentWorkspaceTabs.length < 2 || !s.activeTabId) break;
            const idx = currentWorkspaceTabs.findIndex((tab) => tab.id === s.activeTabId);
            const next = currentWorkspaceTabs[(idx + 1) % currentWorkspaceTabs.length];
            if (next) await api.tabs.activate(next.id);
            break;
          }
          case 'tab.prev': {
            if (currentWorkspaceTabs.length < 2 || !s.activeTabId) break;
            const idx = currentWorkspaceTabs.findIndex((tab) => tab.id === s.activeTabId);
            const prev =
              currentWorkspaceTabs[
                (idx - 1 + currentWorkspaceTabs.length) % currentWorkspaceTabs.length
              ];
            if (prev) await api.tabs.activate(prev.id);
            break;
          }
          case 'tab.mute':
            if (s.activeTabId) await api.tabs.toggleMute(s.activeTabId);
            break;
          case 'tab.hibernateAll': {
            const count = await api.tabs.hibernateInactive();
            showToast(
              count > 0 ? `${count} ${tr('tabs.hibernated')}` : tr('eco.hibernateNow'),
              'success'
            );
            break;
          }
          case 'nav.focusOmnibox':
          case 'nav.focus-omnibox':
            focusOmnibox();
            break;
          case 'nav.focusSearch':
            window.dispatchEvent(new CustomEvent('aether:focus-omnibox-search'));
            break;
          case 'nav.reload':
            if (s.activeTabId) await api.tabs.reload(s.activeTabId, false);
            break;
          case 'nav.hardReload':
            if (s.activeTabId) await api.tabs.reload(s.activeTabId, true);
            break;
          case 'nav.back':
            if (s.activeTabId) await api.tabs.goBack(s.activeTabId);
            break;
          case 'nav.forward':
            if (s.activeTabId) await api.tabs.goForward(s.activeTabId);
            break;
          case 'nav.home':
            if (s.activeTabId) {
              await api.tabs.navigate(s.activeTabId, s.homepageUrl || INTERNAL_NEW_TAB_URL);
            }
            break;
          case 'nav.stop':
            if (s.activeTabId) await api.tabs.stop(s.activeTabId);
            break;
          case 'nav.escape':
            if (s.hasStaticOverlay || omniboxDropdownOpenRef.current) {
              closeAllOverlays(s.activeTabId);
              if (s.glassDrawerOpen) setGlassDrawerOpen?.(false);
            } else if (s.currentPrompt) {
              await respondPermissionPrompt('deny', false);
            } else if (s.sidebarPanel !== 'none') {
              setSidebarPanel('none');
            } else if (s.sidebarAppOpen) {
              await closeSidebarApp();
            } else if (currentActiveTab?.isLoading && s.activeTabId) {
              await api.tabs.stop(s.activeTabId);
            }
            break;
          case 'view.commandPalette':
            setCommandPaletteOpen(true);
            break;
          case 'view.splitView':
            if (s.splitViewEnabled) {
              await api.splitView.disable();
              showToast(tr('split.exit'), 'info');
            } else {
              await api.splitView.enable();
              showToast(tr('toolbar.splitView'), 'info');
            }
            break;
          case 'view.sidebar':
            setSidebarPanel(s.sidebarPanel !== 'none' ? 'none' : 'ai');
            break;
          case 'view.bookmarksBar':
            await api.settings.update({ showBookmarksBar: !s.showBookmarksBar });
            break;
          case 'view.verticalTabs': {
            const nextVertical = s.tabLayout !== 'vertical';
            await api.settings.update({
              tabLayout: nextVertical ? 'vertical' : 'horizontal',
              chromeStyle: nextVertical
                ? 'spatial'
                : s.chromeStyle === 'classic'
                  ? 'classic'
                  : 'island',
            });
            break;
          }
          case 'view.readerMode':
          case 'tools.readerMode':
            await toggleReaderMode();
            break;
          case 'view.zoomIn':
            if (currentActiveTab) {
              const z = Math.min(
                MAX_ZOOM_FACTOR,
                Number((currentActiveTab.zoomFactor + 0.1).toFixed(2))
              );
              await api.tabs.setZoom(currentActiveTab.id, z);
              showToast(`${tr('menu.zoom')} ${Math.round(z * 100)}%`, 'info');
            }
            break;
          case 'view.zoomOut':
            if (currentActiveTab) {
              const z = Math.max(
                MIN_ZOOM_FACTOR,
                Number((currentActiveTab.zoomFactor - 0.1).toFixed(2))
              );
              await api.tabs.setZoom(currentActiveTab.id, z);
              showToast(`${tr('menu.zoom')} ${Math.round(z * 100)}%`, 'info');
            }
            break;
          case 'view.zoomReset':
            if (s.activeTabId) {
              await api.tabs.setZoom(s.activeTabId, 1);
              showToast(`${tr('menu.zoom')} 100%`, 'info');
            }
            break;
          case 'window.new':
            await api.window.newWindow();
            break;
          case 'window.fullscreen':
            await api.window.toggleFullScreen();
            break;
          case 'app.settings':
          case 'view.settings':
            await openInternalPage('settings');
            break;
          case 'tools.findInPage':
            if (findBarOpenRef.current) {
              window.dispatchEvent(new CustomEvent('aether:focus-findbar'));
            } else {
              setFindBarOpen(true);
            }
            break;
          case 'tools.findNext':
            if (findBarOpenRef.current) {
              window.dispatchEvent(new CustomEvent('aether:find-next'));
            } else {
              setFindBarOpen(true);
            }
            break;
          case 'tools.findPrev':
            if (findBarOpenRef.current) {
              window.dispatchEvent(new CustomEvent('aether:find-prev'));
            } else {
              setFindBarOpen(true);
            }
            break;
          case 'tools.devTools':
            if (s.activeTabId) await api.tabs.toggleDevTools(s.activeTabId);
            break;
          case 'tools.downloads':
            await openInternalPage('downloads');
            break;
          case 'tools.history':
            await openInternalPage('history');
            break;
          case 'tools.bookmarks':
            await openInternalPage('bookmarks');
            break;
          case 'tools.viewSource':
            if (currentActiveTab && /^https?:\/\//i.test(currentActiveTab.url)) {
              await api.tabs.viewSource(currentActiveTab.id);
            }
            break;
          case 'tools.bookmark': {
            if (!currentActiveTab || isInternalUrl(currentActiveTab.url)) break;
            const ev = new CustomEvent('aether:open-bookmark-popover', { cancelable: true });
            window.dispatchEvent(ev);
            if (!ev.defaultPrevented) {
              const alreadyBookmarked = await api.bookmarks.isBookmarked(currentActiveTab.url);
              if (!alreadyBookmarked) {
                await api.bookmarks.add({
                  title: currentActiveTab.title || currentActiveTab.url,
                  url: currentActiveTab.url,
                  favicon: currentActiveTab.favicon,
                  folder: BOOKMARKS_BAR_FOLDER_ID,
                });
                await refreshBookmarksRef.current();
                showToast(tr('toolbar.bookmarkPage'), 'success');
              }
            }
            break;
          }
          case 'tools.print':
            if (s.activeTabId) await api.tabs.print(s.activeTabId);
            break;
          case 'tools.screenshot':
            setActivePopover('screenshot');
            break;
          case 'privacy.privateTab':
            await api.window.newWindow({ isPrivate: true });
            break;
          case 'privacy.shieldPanel':
          case 'security.shieldPopover':
            setActivePopover('shield');
            break;
          case 'tab.search':
            setActivePopover('tab-search');
            break;
          case 'privacy.clear-data':
            setClearDataModalOpen(true);
            break;
          case 'ui.toggle-zen-mode':
            setZenMode(!s.zenMode);
            break;
          case 'tab.visual-switcher':
            setVisualSwitcherOpen(!s.visualSwitcherOpen);
            break;
          case 'nav.copy-clean-url':
            if (currentActiveTab && s.activeTabId) {
              const copied = await api.tabs.copyCleanUrl(s.activeTabId, currentActiveTab.url);
              if (copied) {
                showToast(tr('qr.copiedClean'), 'success');
              } else {
                showToast(tr('common.actionFailed'), 'error');
              }
            }
            break;
        }
      } catch (err) {
        console.warn('[App] Shortcut failed:', shortcutId, err);
        showToast(tr('common.actionFailed'), 'error');
      }
    },
    [
      api,
      tabsRef,
      omniboxDropdownOpenRef,
      focusOmnibox,
      setActivePopover,
      setCommandPaletteOpen,
      setFindBarOpen,
      setClearDataModalOpen,
      setZenMode,
      setVisualSwitcherOpen,
      setGlassDrawerOpen,
      setSidebarPanel,
      closeSidebarApp,
      toggleReaderMode,
      openInternalPage,
      closeAllOverlays,
      respondPermissionPrompt,
      showToast,
    ]
  );

  const runShortcutRef = useRef(runShortcut);
  runShortcutRef.current = runShortcut;
  const activeTabForEsc = useMemo(
    () =>
      (tabsRef.current ?? []).find(
        (tab) => tab.id === activeTabId && tab.workspaceId === activeWorkspaceId
      ) ?? null,
    [tabsRef, activeTabId, activeWorkspaceId]
  );
  const escapeContextRef = useRef({
    hasStaticOverlay,
    hasPrompt: Boolean(currentPrompt),
    hasSidebar: sidebarPanel !== 'none' || Boolean(sidebarAppState.open),
    isLoading: Boolean(activeTabForEsc?.isLoading),
  });
  escapeContextRef.current = {
    hasStaticOverlay,
    hasPrompt: Boolean(currentPrompt),
    hasSidebar: sidebarPanel !== 'none' || Boolean(sidebarAppState.open),
    isLoading: Boolean(activeTabForEsc?.isLoading),
  };

  // Subscribe to shortcuts forwarded by native Rust WebView2 or mouse gestures
  useEffect(() => {
    const unsubIpc = api.on.shortcutTriggered((shortcutId) => {
      void runShortcutRef.current(shortcutId);
    });
    const onCustomShortcut = (ev: Event) => {
      const id = (ev as CustomEvent<string>).detail;
      if (typeof id === 'string' && id) {
        void runShortcutRef.current(id);
      }
    };
    window.addEventListener('aether:run-shortcut', onCustomShortcut);
    return () => {
      unsubIpc();
      window.removeEventListener('aether:run-shortcut', onCustomShortcut);
    };
  }, [api]);

  const comboToActionMap = useMemo(() => {
    const resolved = resolveEffectiveShortcuts(settings.shortcutOverrides);
    const map = new Map<string, ShortcutActionId>();
    for (const [actionId, combo] of Object.entries(resolved) as Array<[ShortcutActionId, string]>) {
      if (combo) map.set(combo, actionId);
    }
    return map;
  }, [settings.shortcutOverrides]);
  const comboToActionMapRef = useRef(comboToActionMap);
  comboToActionMapRef.current = comboToActionMap;

  // Global keyboard listener inside renderer chrome (bound once, supports custom shortcut overrides)
  useEffect(() => {
    const dispatch = (id: string) => {
      void runShortcutRef.current(id);
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || e.defaultPrevented) return;
      const ctrl = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();

      if (e.key === 'Escape') {
        if (hasActiveFocusTrap()) {
          return;
        }
        const esc = escapeContextRef.current;
        if (
          esc.hasStaticOverlay ||
          omniboxDropdownOpenRef.current ||
          esc.hasPrompt ||
          esc.hasSidebar ||
          esc.isLoading
        ) {
          e.preventDefault();
          dispatch('nav.escape');
        }
        return;
      }

      const target = e.target as HTMLElement | null;
      const isEditableTarget = Boolean(
        target &&
          (target.tagName === 'INPUT' ||
            target.tagName === 'TEXTAREA' ||
            target.tagName === 'SELECT' ||
            target.isContentEditable)
      );
      const isFunctionKey = /^F([1-9]|1[0-2])$/i.test(e.key);
      const isAltGraph =
        e.key === 'AltGraph' ||
        (Boolean(e.getModifierState?.('AltGraph')) && (ctrl || !e.altKey));
      if (isAltGraph) {
        return;
      }
      if (isEditableTarget && !ctrl && !e.altKey && !isFunctionKey) {
        return;
      }

      const combo = eventToKeyCombo(e);
      if (combo) {
        const customAction = comboToActionMapRef.current.get(combo);
        if (customAction) {
          e.preventDefault();
          dispatch(customAction);
          return;
        }
      }

      // Secondary fixed/alias shortcuts that do not conflict with custom overrides
      if (e.key === 'F3') {
        e.preventDefault();
        dispatch(e.shiftKey ? 'tools.findPrev' : 'tools.findNext');
        return;
      }
      if (e.key === 'F5') {
        e.preventDefault();
        dispatch(ctrl ? 'nav.hardReload' : 'nav.reload');
        return;
      }
      if (e.key === 'F6') {
        e.preventDefault();
        dispatch('nav.focusOmnibox');
        return;
      }
      if (e.altKey && !ctrl && key === 'd') {
        e.preventDefault();
        dispatch('nav.focusOmnibox');
        return;
      }
      if (e.altKey && !ctrl && !e.shiftKey && /^[1-4]$/.test(e.key)) {
        e.preventDefault();
        dispatch(`workspace.select-${e.key}`);
        return;
      }
      if (!ctrl) return;

      if (e.key === 'F4') {
        e.preventDefault();
        dispatch('tab.close');
      } else if (key === 'p' && e.shiftKey) {
        e.preventDefault();
        dispatch('view.commandPalette');
      } else if (key === 'i' && e.shiftKey) {
        e.preventDefault();
        dispatch('tools.devTools');
      } else if (e.key === 'PageUp') {
        e.preventDefault();
        dispatch('tab.prev');
      } else if (e.key === 'PageDown') {
        e.preventDefault();
        dispatch('tab.next');
      } else if (e.key === '+') {
        e.preventDefault();
        dispatch('view.zoomIn');
      } else if (/^[1-9]$/.test(e.key)) {
        e.preventDefault();
        dispatch(`tab.select-${e.key}`);
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [omniboxDropdownOpenRef]);

  // Global mouse side back/forward buttons inside chrome UI
  useEffect(() => {
    const onMouseUpSide = (e: MouseEvent) => {
      if (e.button === 3) {
        e.preventDefault();
        void runShortcutRef.current('nav.back');
      } else if (e.button === 4) {
        e.preventDefault();
        void runShortcutRef.current('nav.forward');
      }
    };
    window.addEventListener('mouseup', onMouseUpSide);
    return () => window.removeEventListener('mouseup', onMouseUpSide);
  }, []);

  return null;
});
ShellShortcutController.displayName = 'ShellShortcutController';

function hasChromeEditableFocus(): boolean {
  if (typeof document === 'undefined') return false;
  const el = document.activeElement as HTMLElement | null;
  if (!el) return false;
  if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') return true;
  if (el.isContentEditable) return true;
  const ce = el.getAttribute?.('contenteditable');
  return ce !== null && ce !== 'false';
}

interface OverlayCutoutSyncProps {
  hasVisibleWebTab: boolean;
  hasReaderContent: boolean;
  hasRegionCapture: boolean;
  hasStaticFloatingUi: boolean;
  showBookmarksBar: boolean;
  sidebarPanel: string;
  verticalTabsCollapsed: boolean;
  tabLayout: string;
  chromeStyle: string;
  zenMode: boolean;
  splitViewEnabled: boolean;
  splitViewRatio: number;
  isFullScreen: boolean;
  viewportRef: React.RefObject<HTMLDivElement | null>;
  viewportEl: HTMLDivElement | null;
  overlayRegionRef: React.RefObject<HTMLDivElement | null>;
  bookmarksRegionRef: React.RefObject<HTMLDivElement | null>;
  toolbarRegionRef: React.RefObject<HTMLDivElement | null>;
  verticalRegionRef: React.RefObject<HTMLDivElement | null>;
  radiusCacheRef: React.MutableRefObject<WeakMap<HTMLElement, number>>;
}

/** Isolated cutout observer so Omnibox dropdown & split-drag updates never tear down DOM observers. */
const OverlayCutoutSync: React.FC<OverlayCutoutSyncProps> = React.memo(
  ({
    hasVisibleWebTab,
    hasReaderContent,
    hasRegionCapture,
    hasStaticFloatingUi,
    showBookmarksBar,
    sidebarPanel,
    verticalTabsCollapsed,
    tabLayout,
    chromeStyle,
    zenMode,
    splitViewEnabled,
    splitViewRatio,
    isFullScreen: isFullScreenProp,
    viewportRef,
    viewportEl,
    overlayRegionRef,
    bookmarksRegionRef,
    toolbarRegionRef,
    verticalRegionRef,
    radiusCacheRef,
  }) => {
    const api = useApi();
    const { omniboxDropdownOpen } = useOmniboxOverlay();
    const { cutoutCacheVersion } = useCutoutVersion();
    const lastCutoutSigRef = useRef<string>('');
    const hadCutoutsRef = useRef(false);
    const hasActiveFloatingUi = hasStaticFloatingUi || omniboxDropdownOpen;

    const stateRef = useRef({
      isFullScreen: isFullScreenProp,
      hasVisibleWebTab,
      hasReaderContent,
      hasRegionCapture,
      showBookmarksBar,
      viewportEl,
    });
    stateRef.current = {
      isFullScreen: isFullScreenProp,
      hasVisibleWebTab,
      hasReaderContent,
      hasRegionCapture,
      showBookmarksBar,
      viewportEl,
    };

    const scheduleSyncRef = useRef<() => void>(() => {});
    const ensureObserversRef = useRef<() => void>(() => {});

    // Attach observers & listeners ONCE; volatile state is read via stateRef.
    useEffect(() => {
      let rafId = 0;
      const observedCutouts = new Set<HTMLElement>();
      const observedMoRoots = new WeakSet<HTMLElement>();
      const observedViewports = new WeakSet<HTMLElement>();

      const scheduleSync = () => {
        if (!rafId) {
          rafId = window.requestAnimationFrame(syncCutouts);
        }
      };

      const ro =
        typeof ResizeObserver !== 'undefined' ? new ResizeObserver(() => scheduleSync()) : null;
      const mo = new MutationObserver(scheduleSync);

      const attributeObserveOptions: MutationObserverInit = {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: [
          'style',
          'class',
          'data-aether-cutout',
          'data-cutout-interactive',
          'data-aether-cutout-persistent',
        ],
      };

      const ensureObservers = () => {
        const s = stateRef.current;
        const targetViewport = s.viewportEl ?? viewportRef.current;
        if (ro && targetViewport && !observedViewports.has(targetViewport)) {
          observedViewports.add(targetViewport);
          ro.observe(targetViewport);
        }
        if (overlayRegionRef.current && !observedMoRoots.has(overlayRegionRef.current)) {
          observedMoRoots.add(overlayRegionRef.current);
          mo.observe(overlayRegionRef.current, attributeObserveOptions);
        }
        if (
          s.showBookmarksBar &&
          bookmarksRegionRef.current &&
          !observedMoRoots.has(bookmarksRegionRef.current)
        ) {
          observedMoRoots.add(bookmarksRegionRef.current);
          mo.observe(bookmarksRegionRef.current, { childList: true, subtree: true });
        }
        if (toolbarRegionRef.current && !observedMoRoots.has(toolbarRegionRef.current)) {
          observedMoRoots.add(toolbarRegionRef.current);
          mo.observe(toolbarRegionRef.current, { childList: true, subtree: true });
        }
        if (verticalRegionRef.current && !observedMoRoots.has(verticalRegionRef.current)) {
          observedMoRoots.add(verticalRegionRef.current);
          mo.observe(verticalRegionRef.current, { childList: true, subtree: true });
        }
      };

      const collectCutoutNodes = (showBmBar: boolean): HTMLElement[] => {
        const nodes: HTMLElement[] = [];
        const regions: Array<HTMLElement | null> = [
          overlayRegionRef.current,
          showBmBar ? bookmarksRegionRef.current : null,
          toolbarRegionRef.current,
          verticalRegionRef.current,
        ];
        for (const region of regions) {
          if (!region) continue;
          region.querySelectorAll<HTMLElement>('[data-aether-cutout="true"]').forEach((el) => {
            nodes.push(el);
          });
        }
        return nodes;
      };

      const clearObservedCutouts = () => {
        if (!ro || observedCutouts.size === 0) return;
        for (const prevEl of observedCutouts) {
          ro.unobserve(prevEl);
        }
        observedCutouts.clear();
      };

      function syncCutouts() {
        rafId = 0;
        const current = stateRef.current;
        const { isFullScreen } = current;

        if (isFullScreen) {
          clearObservedCutouts();
          hadCutoutsRef.current = false;
          const preserveChromeFocus = hasChromeEditableFocus();
          const fsSig = `empty-fs#${preserveChromeFocus ? 1 : 0}`;
          if (lastCutoutSigRef.current !== fsSig) {
            lastCutoutSigRef.current = fsSig;
            api.window.setOverlayCutouts([], false, preserveChromeFocus).catch(() => {});
          }
          return;
        }
        if (!current.hasVisibleWebTab || current.hasReaderContent || current.hasRegionCapture) {
          clearObservedCutouts();
          const hadCutouts = hadCutoutsRef.current;
          hadCutoutsRef.current = false;
          if (!hadCutouts && lastCutoutSigRef.current.startsWith('empty#')) {
            return;
          }
          const preserveChromeFocus = hasChromeEditableFocus();
          const emptySig = `empty#${preserveChromeFocus ? 1 : 0}`;
          if (hadCutouts || lastCutoutSigRef.current !== emptySig) {
            lastCutoutSigRef.current = emptySig;
            api.window.setOverlayCutouts([], false, preserveChromeFocus).catch(() => {});
          }
          return;
        }
        if (document.hidden || window.innerWidth === 0 || window.innerHeight === 0) return;

        ensureObservers();
        const nodes = collectCutoutNodes(current.showBookmarksBar);
        // Zero-cutout MPO fast-path: skip ResizeObserver tracking, layout reads, and style recalcs.
        if (nodes.length === 0) {
          clearObservedCutouts();
          const hadCutouts = hadCutoutsRef.current;
          hadCutoutsRef.current = false;
          if (!hadCutouts && lastCutoutSigRef.current.startsWith('empty#')) {
            return;
          }
          const preserveChromeFocus = hasChromeEditableFocus();
          const emptySig = `empty#${preserveChromeFocus ? 1 : 0}`;
          if (hadCutouts || lastCutoutSigRef.current !== emptySig) {
            lastCutoutSigRef.current = emptySig;
            api.window.setOverlayCutouts([], false, preserveChromeFocus).catch(() => {});
          }
          return;
        }

        const activeSet = new Set<HTMLElement>(nodes);

        if (ro) {
          for (const prevEl of observedCutouts) {
            if (!activeSet.has(prevEl)) {
              ro.unobserve(prevEl);
              observedCutouts.delete(prevEl);
            }
          }
          for (const el of nodes) {
            if (!observedCutouts.has(el)) {
              ro.observe(el);
              observedCutouts.add(el);
            }
          }
        }

        const rects: OverlayCutoutRect[] = [];
        let interactive = false;
        const vpRect = (current.viewportEl ?? viewportRef.current)?.getBoundingClientRect() ?? null;

        for (const el of nodes) {
          const r = el.getBoundingClientRect();
          if (r.width <= 0 || r.height <= 0) continue;
          if (
            vpRect &&
            vpRect.width > 0 &&
            vpRect.height > 0 &&
            r.left <= vpRect.left + 4 &&
            r.top <= vpRect.top + 4 &&
            r.right >= vpRect.right - 4 &&
            r.bottom >= vpRect.bottom - 4
          ) {
            continue;
          }
          let radius = radiusCacheRef.current.get(el);
          if (radius === undefined) {
            radius = Math.round(
              parseFloat(window.getComputedStyle(el).borderTopLeftRadius || '0') || 0
            );
            radiusCacheRef.current.set(el, radius);
          }
          const persistent = el.dataset.aetherCutoutPersistent === 'true';
          rects.push({
            x: Math.round(r.left),
            y: Math.round(r.top),
            width: Math.round(r.width),
            height: Math.round(r.height),
            radius,
            ...(persistent ? { persistent: true, kind: 'persistent' } : {}),
          });
          if (el.dataset.cutoutInteractive === 'true') {
            interactive = true;
          }
        }

        hadCutoutsRef.current = rects.length > 0;
        const preserveChromeFocus = hasChromeEditableFocus();
        const sig =
          rects.length === 0
            ? `empty#${preserveChromeFocus ? 1 : 0}`
            : `${rects
                .map(
                  (c) =>
                    `${c.x},${c.y},${c.width},${c.height},${c.radius},${c.persistent ? 1 : 0}`
                )
                .join('|')}#${interactive ? 1 : 0}#${preserveChromeFocus ? 1 : 0}`;

        if (sig !== lastCutoutSigRef.current) {
          lastCutoutSigRef.current = sig;
          api.window.setOverlayCutouts(rects, interactive, preserveChromeFocus).catch(() => {});
        }
      }

      scheduleSyncRef.current = scheduleSync;
      ensureObserversRef.current = ensureObservers;
      ensureObservers();
      scheduleSync();

      const unsubDismiss = api.on.dismissOverlays(() => {
        lastCutoutSigRef.current = '';
        scheduleSync();
      });

      window.addEventListener('resize', scheduleSync);
      window.addEventListener('aether:sync-cutouts', scheduleSync);
      document.addEventListener('visibilitychange', scheduleSync);
      return () => {
        if (rafId) window.cancelAnimationFrame(rafId);
        scheduleSyncRef.current = () => {};
        ensureObserversRef.current = () => {};
        unsubDismiss();
        mo.disconnect();
        ro?.disconnect();
        observedCutouts.clear();
        window.removeEventListener('resize', scheduleSync);
        window.removeEventListener('aether:sync-cutouts', scheduleSync);
        document.removeEventListener('visibilitychange', scheduleSync);
      };
    }, [
      api,
      viewportRef,
      overlayRegionRef,
      bookmarksRegionRef,
      toolbarRegionRef,
      verticalRegionRef,
      radiusCacheRef,
    ]);

    // Invalidate last sig only on structural layout/cache shifts (never on 60fps splitRatio drag).
    useEffect(() => {
      lastCutoutSigRef.current = '';
    }, [
      showBookmarksBar,
      sidebarPanel,
      verticalTabsCollapsed,
      tabLayout,
      chromeStyle,
      zenMode,
      cutoutCacheVersion,
      splitViewEnabled,
    ]);

    // Lightweight trigger when layout or overlay flags change (zero observer teardown).
    useEffect(() => {
      ensureObserversRef.current();
      scheduleSyncRef.current();
    }, [
      hasVisibleWebTab,
      hasReaderContent,
      hasRegionCapture,
      hasActiveFloatingUi,
      omniboxDropdownOpen,
      showBookmarksBar,
      sidebarPanel,
      verticalTabsCollapsed,
      tabLayout,
      chromeStyle,
      zenMode,
      cutoutCacheVersion,
      splitViewEnabled,
      splitViewRatio,
      isFullScreenProp,
      viewportEl,
    ]);

    return null;
  }
);
OverlayCutoutSync.displayName = 'OverlayCutoutSync';

const BrowserShell: React.FC = () => {
  const api = useApi();
  const { settings, hydrated } = useSettingsCore();
  const { windowState } = useWindowState();
  const { sidebarAppState } = useSidebarApp();
  const {
    tabs,
    activeTab,
    activeWorkspace,
    splitView,
  } = useTabsCore();
  const omniboxDispatch = useOmniboxOverlayDispatch();
  const {
    sidebarPanel,
    verticalTabsCollapsed,
    glassDrawerOpen = false,
    setGlassDrawerOpen,
    activePopover,
    commandPaletteOpen,
    findBarOpen,
    clearDataModalOpen,
    zenMode,
    visualSwitcherOpen,
    qrModalOpen,
    regionCaptureOpen,
    readerContent,
    tabContextMenu,
    setActivePopover,
    setCommandPaletteOpen,
    setFindBarOpen,
    setClearDataModalOpen,
    setVisualSwitcherOpen,
    setQrModalOpen,
    setRegionCaptureOpen,
    setTabContextMenu,
  } = useOverlayCore();
  const { t } = useI18n();

  const viewportRef = useRef<HTMLDivElement>(null);
  const [viewportEl, setViewportEl] = useState<HTMLDivElement | null>(null);
  const bindViewportRef = useCallback((node: HTMLDivElement | null) => {
    viewportRef.current = node;
    setViewportEl(node);
  }, []);
  const overlayRegionRef = useRef<HTMLDivElement>(null);
  const toolbarRegionRef = useRef<HTMLDivElement>(null);
  const verticalRegionRef = useRef<HTMLDivElement>(null);
  const bookmarksRegionRef = useRef<HTMLDivElement>(null);
  const radiusCacheRef = useRef(new WeakMap<HTMLElement, number>());
  const [viewportLeft, setViewportLeft] = useState(0);
  const viewportLeftRef = useRef(0);
  const lastInsetsSigRef = useRef<string>('');

  const isFullScreen = windowState.isFullScreen;
  const isFullScreenRef = useRef(isFullScreen);
  isFullScreenRef.current = isFullScreen;
  const hideChrome = isFullScreen;
  const edgeToEdge = isFullScreen || zenMode;
  const rawChromeStyle = settings.chromeStyle ?? 'island';
  const effectiveChromeStyle =
    settings.tabLayout === 'horizontal' && rawChromeStyle === 'spatial'
      ? 'island'
      : rawChromeStyle;
  const useIslandHeader = settings.tabLayout === 'horizontal' && effectiveChromeStyle === 'island';
  const useVerticalAura =
    !hideChrome && !zenMode && settings.tabLayout === 'vertical' && effectiveChromeStyle !== 'classic';
  const useFramedCanvas = (settings.framedCanvas ?? true) && !edgeToEdge && !windowState.isMaximized;
  const useFramedCanvasRef = useRef(useFramedCanvas);
  useFramedCanvasRef.current = useFramedCanvas;

  // Sync exact native WebView2 insets whenever chrome geometry changes
  const syncInsets = useCallback(() => {
    if (isFullScreenRef.current) {
      document.documentElement?.style?.setProperty?.('--aether-chrome-top', '0px');
      document.documentElement?.style?.setProperty?.('--aether-left-offset', '0px');
      if (viewportLeftRef.current !== 0) {
        viewportLeftRef.current = 0;
        setViewportLeft(0);
      }
      const fsSig = '0,0,0,0,0,none';
      if (lastInsetsSigRef.current === fsSig) return;
      lastInsetsSigRef.current = fsSig;
      const fsPayload: ChromeLayoutInsets = {
        top: 0,
        left: 0,
        right: 0,
        bottom: 0,
        cornerRadius: 0,
        maxButtonRect: null,
      };
      api.window.setInsets(fsPayload).catch(() => {});
      return;
    }
    if (document.hidden || window.innerWidth === 0 || window.innerHeight === 0) return;
    const el = viewportRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const top = Math.round(rect.top);
    const left = Math.round(rect.left);
    document.documentElement?.style?.setProperty?.('--aether-chrome-top', `${top}px`);
    document.documentElement?.style?.setProperty?.('--aether-left-offset', `${left}px`);
    if (viewportLeftRef.current !== left) {
      viewportLeftRef.current = left;
      setViewportLeft(left);
    }
    const right = Math.max(0, Math.round(window.innerWidth - rect.right));
    const bottom = Math.max(0, Math.round(window.innerHeight - rect.bottom));
    const cornerRadius = useFramedCanvasRef.current ? 12 : 0;
    let maxButtonRect: { x: number; y: number; width: number; height: number } | null = null;
    const maxButtons = document.querySelectorAll<HTMLElement>('[data-aether-max-button="true"]');
    for (const btn of Array.from(maxButtons)) {
      const r = btn.getBoundingClientRect();
      if (r.width > 0 && r.height > 0) {
        maxButtonRect = {
          x: Math.round(r.left),
          y: Math.round(r.top),
          width: Math.round(r.width),
          height: Math.round(r.height),
        };
        break;
      }
    }
    const sig = `${top},${left},${right},${bottom},${cornerRadius},${
      maxButtonRect
        ? `${maxButtonRect.x},${maxButtonRect.y},${maxButtonRect.width},${maxButtonRect.height}`
        : 'none'
    }`;
    if (sig === lastInsetsSigRef.current) return;
    lastInsetsSigRef.current = sig;
    const payload: ChromeLayoutInsets = {
      top,
      left,
      right,
      bottom,
      cornerRadius,
      maxButtonRect,
    };
    api.window.setInsets(payload).catch(() => {});
  }, [api]);

  const scheduleSyncInsetsRef = useRef<() => void>(() => {});
  useEffect(() => {
    const el = viewportEl;
    if (!el) return;
    let raf = 0;
    const onSyncInsets = () => {
      if (raf) return;
      raf = window.requestAnimationFrame(() => {
        raf = 0;
        syncInsets();
      });
    };
    scheduleSyncInsetsRef.current = onSyncInsets;
    onSyncInsets();
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(onSyncInsets) : null;
    ro?.observe(el);
    window.addEventListener('resize', onSyncInsets);
    window.addEventListener('aether:sync-insets', onSyncInsets);
    document.addEventListener('visibilitychange', onSyncInsets);
    return () => {
      if (raf) window.cancelAnimationFrame(raf);
      scheduleSyncInsetsRef.current = () => {};
      ro?.disconnect();
      window.removeEventListener('resize', onSyncInsets);
      window.removeEventListener('aether:sync-insets', onSyncInsets);
      document.removeEventListener('visibilitychange', onSyncInsets);
    };
  }, [syncInsets, viewportEl]);

  useEffect(() => {
    scheduleSyncInsetsRef.current();
  }, [
    settings.tabLayout,
    effectiveChromeStyle,
    settings.framedCanvas,
    settings.showBookmarksBar,
    settings.compactMode,
    splitView.enabled,
    sidebarPanel,
    sidebarAppState.open,
    sidebarAppState.width,
    verticalTabsCollapsed,
    glassDrawerOpen,
    useVerticalAura,
    findBarOpen,
    zenMode,
    windowState.isFullScreen,
    windowState.isMaximized,
  ]);

  const chromeReadySentRef = useRef(false);
  useEffect(() => {
    if (chromeReadySentRef.current) return;
    chromeReadySentRef.current = true;
    api.window.chromeReady?.().catch(() => {});
  }, [api]);

  // Close floating overlays when entering fullscreen so hidden modals never trap focus behind WebView2
  useEffect(() => {
    if (!isFullScreen) return;
    setActivePopover('none');
    setCommandPaletteOpen(false);
    setClearDataModalOpen(false);
    setVisualSwitcherOpen(false);
    setQrModalOpen(false);
    setRegionCaptureOpen(false);
    setTabContextMenu(null);
    setFindBarOpen(false);
    setGlassDrawerOpen?.(false);
    omniboxDispatch.setOmniboxDropdownOpen(false);
  }, [
    isFullScreen,
    setActivePopover,
    setCommandPaletteOpen,
    setClearDataModalOpen,
    setVisualSwitcherOpen,
    setQrModalOpen,
    setRegionCaptureOpen,
    setTabContextMenu,
    setFindBarOpen,
    setGlassDrawerOpen,
    omniboxDispatch,
  ]);

  const splitDragCleanupRef = useRef<(() => void) | null>(null);
  const [internalResetKey, setInternalResetKey] = useState(0);

  useEffect(() => {
    return () => {
      splitDragCleanupRef.current?.();
    };
  }, []);

  useLayoutEffect(() => {
    if (typeof document === 'undefined' || !document.documentElement) return;
    const root = document.documentElement;
    root.classList.toggle('aether-mica', Boolean(settings.micaBackdrop));
    return () => {
      root.classList.remove('aether-mica');
    };
  }, [settings.micaBackdrop]);

  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);

  useLayoutEffect(() => {
    if (typeof document === 'undefined' || !document.documentElement) return;
    const root = document.documentElement;
    root.classList.toggle('aether-private-mode', isPrivateMode);
    if (isPrivateMode) {
      root.setAttribute('data-private-mode', 'true');
      root.classList.add('dark');
    } else {
      root.removeAttribute('data-private-mode');
    }
    return () => {
      root.classList.remove('aether-private-mode');
      root.removeAttribute('data-private-mode');
    };
  }, [isPrivateMode]);

  const isSplitActive = splitView.enabled && !isFullScreen;
  const leftSplitTab = useMemo(
    () => (isSplitActive && splitView.leftTabId ? tabs.find((tab) => tab.id === splitView.leftTabId) ?? null : null),
    [isSplitActive, splitView.leftTabId, tabs]
  );
  const rightSplitTab = useMemo(
    () => (isSplitActive && splitView.rightTabId ? tabs.find((tab) => tab.id === splitView.rightTabId) ?? null : null),
    [isSplitActive, splitView.rightTabId, tabs]
  );

  const showInternalPage = !activeTab || isInternalUrl(activeTab.url);
  const hasVisibleWebTab = isSplitActive
    ? Boolean(
        (leftSplitTab && !isInternalUrl(leftSplitTab.url)) ||
          (rightSplitTab && !isInternalUrl(rightSplitTab.url))
      )
    : Boolean(activeTab && !isInternalUrl(activeTab.url));

  // Reset cached border-radius values when theme or density mode changes
  useEffect(() => {
    radiusCacheRef.current = new WeakMap<HTMLElement, number>();
  }, [settings.theme, settings.compactMode]);

  // Live zero-freeze WebView2 cutout sync: scoped to overlay/toast/status/bookmarks regions
  // (never observing document.body) and caches borderRadius per element to avoid style recalcs.
  const hasStaticFloatingUi =
    !isFullScreen &&
    (activePopover !== 'none' ||
      commandPaletteOpen ||
      clearDataModalOpen ||
      visualSwitcherOpen ||
      qrModalOpen ||
      regionCaptureOpen ||
      tabContextMenu !== null);

  const splitRatio = splitView.ratio;

  const stageMainContent = (
    <main
      className={`relative flex-1 min-w-0 h-full flex flex-col overflow-hidden bg-chrome-bg ${
        edgeToEdge
          ? ''
          : useFramedCanvas
            ? `aether-stage-frame ${
                isPrivateMode ? 'border-violet-400/35' : ''
              }`
            : isPrivateMode
              ? 'border-t border-violet-400/35'
              : 'border-t border-chrome'
      }`}
    >
      <div
        ref={bindViewportRef}
        style={{ '--split-ratio': String(splitRatio) } as React.CSSProperties}
        className="relative flex-1 min-w-0 w-full h-full overflow-hidden"
      >
        {isSplitActive ? (
          <>
            {leftSplitTab && isInternalUrl(leftSplitTab.url) && (
              <div
                data-aether-internal-root="true"
                onMouseDown={() => {
                  if (splitView.activePane !== 'left') {
                    void api.splitView.setActivePane('left');
                  }
                }}
                style={{ width: 'calc((100% - 6px) * var(--split-ratio))' }}
                className="absolute top-0 bottom-0 left-0 overflow-hidden bg-chrome-bg"
              >
                <ErrorBoundary
                  key={`split-left-${leftSplitTab.id}-${internalResetKey}`}
                  title={t('error.pageTitle')}
                  description={t('error.genericDesc')}
                  reloadLabel={t('toolbar.reload')}
                  onReset={() => setInternalResetKey((k) => k + 1)}
                >
                  <InternalPageRouter url={leftSplitTab.url} />
                </ErrorBoundary>
              </div>
            )}

            {rightSplitTab && isInternalUrl(rightSplitTab.url) && (
              <div
                data-aether-internal-root="true"
                onMouseDown={() => {
                  if (splitView.activePane !== 'right') {
                    void api.splitView.setActivePane('right');
                  }
                }}
                style={{ left: 'calc((100% - 6px) * var(--split-ratio) + 6px)' }}
                className="absolute top-0 bottom-0 right-0 overflow-hidden bg-chrome-bg"
              >
                <ErrorBoundary
                  key={`split-right-${rightSplitTab.id}-${internalResetKey}`}
                  title={t('error.pageTitle')}
                  description={t('error.genericDesc')}
                  reloadLabel={t('toolbar.reload')}
                  onReset={() => setInternalResetKey((k) => k + 1)}
                >
                  <InternalPageRouter url={rightSplitTab.url} />
                </ErrorBoundary>
              </div>
            )}
          </>
        ) : showInternalPage ? (
          <div data-aether-internal-root="true" className="w-full h-full overflow-hidden">
            <ErrorBoundary
              key={`internal-${activeTab?.id ?? 'none'}-${internalResetKey}`}
              title={t('error.pageTitle')}
              description={t('error.genericDesc')}
              reloadLabel={t('toolbar.reload')}
              onReset={() => setInternalResetKey((k) => k + 1)}
            >
              <InternalPageRouter url={activeTab?.url ?? 'aether://newtab'} />
            </ErrorBoundary>
          </div>
        ) : (
          <div className="relative w-full h-full bg-chrome-bg overflow-hidden" />
        )}

        {isSplitActive && !isFullScreen && (
          <div
            role="separator"
            tabIndex={0}
            aria-orientation="vertical"
            aria-label={t('split.dragToResize')}
            aria-valuenow={Math.round(splitRatio * 100)}
            aria-valuemin={20}
            aria-valuemax={80}
            title={t('split.dragToResize')}
            onDoubleClick={() => {
              viewportRef.current?.style.setProperty('--split-ratio', '0.5');
              void api.splitView.setRatio(0.5);
            }}
            onKeyDown={(e) => {
              if (e.key === 'ArrowLeft') {
                e.preventDefault();
                void api.splitView.setRatio(Math.max(0.2, Number((splitRatio - 0.05).toFixed(3))));
              } else if (e.key === 'ArrowRight') {
                e.preventDefault();
                void api.splitView.setRatio(Math.min(0.8, Number((splitRatio + 0.05).toFixed(3))));
              } else if (e.key === 'Home') {
                e.preventDefault();
                void api.splitView.setRatio(0.2);
              } else if (e.key === 'End') {
                e.preventDefault();
                void api.splitView.setRatio(0.8);
              }
            }}
            onPointerDown={(e) => {
              if (e.button !== 0) return;
              const vp = viewportRef.current;
              if (!vp) return;
              const cachedRect = vp.getBoundingClientRect();
              if (cachedRect.width <= 0) return;
              e.preventDefault();
              splitDragCleanupRef.current?.();
              const dividerEl = e.currentTarget;
              const pointerId = e.pointerId;
              try {
                dividerEl.setPointerCapture(pointerId);
              } catch {
                // ignore synthetic events
              }
              let raf = 0;
              const initialRatio = splitView.ratio;
              let pendingRatio = initialRatio;
              let moved = false;
              const applyRatioDom = () => {
                raf = 0;
                vp.style.setProperty('--split-ratio', String(pendingRatio));
                dividerEl.setAttribute('aria-valuenow', String(Math.round(pendingRatio * 100)));
              };
              const onMove = (ev: PointerEvent) => {
                if (ev.pointerId !== pointerId) return;
                const raw = (ev.clientX - cachedRect.left) / cachedRect.width;
                const nextRatio = Math.max(0.2, Math.min(0.8, Number(raw.toFixed(3))));
                if (nextRatio !== pendingRatio) {
                  moved = true;
                  pendingRatio = nextRatio;
                }
                if (!raf) {
                  raf = window.requestAnimationFrame(applyRatioDom);
                }
              };
              const cleanup = () => {
                if (raf) {
                  window.cancelAnimationFrame(raf);
                  raf = 0;
                }
                window.removeEventListener('pointermove', onMove, true);
                window.removeEventListener('pointerup', onUp, true);
                window.removeEventListener('pointercancel', onCancel, true);
                window.removeEventListener('blur', onCancel);
                try {
                  if (dividerEl.hasPointerCapture?.(pointerId)) {
                    dividerEl.releasePointerCapture(pointerId);
                  }
                } catch {
                  // ignore
                }
                if (splitDragCleanupRef.current === cleanup) {
                  splitDragCleanupRef.current = null;
                }
              };
              const onUp = (ev: PointerEvent) => {
                if (ev.pointerId !== pointerId) return;
                const finalR = pendingRatio;
                const didMove = moved && finalR !== initialRatio;
                cleanup();
                if (didMove) {
                  vp.style.setProperty('--split-ratio', String(finalR));
                  dividerEl.setAttribute('aria-valuenow', String(Math.round(finalR * 100)));
                  void api.splitView.setRatio(finalR);
                } else {
                  vp.style.setProperty('--split-ratio', String(initialRatio));
                  dividerEl.setAttribute('aria-valuenow', String(Math.round(initialRatio * 100)));
                }
              };
              const onCancel = (ev?: Event) => {
                if (ev && 'pointerId' in ev && (ev as PointerEvent).pointerId !== pointerId) {
                  return;
                }
                cleanup();
                vp.style.setProperty('--split-ratio', String(initialRatio));
                dividerEl.setAttribute('aria-valuenow', String(Math.round(initialRatio * 100)));
              };
              splitDragCleanupRef.current = cleanup;
              window.addEventListener('pointermove', onMove, true);
              window.addEventListener('pointerup', onUp, true);
              window.addEventListener('pointercancel', onCancel, true);
              window.addEventListener('blur', onCancel);
            }}
            className="group absolute top-0 bottom-0 z-20 w-[6px] cursor-col-resize flex items-center justify-center bg-chrome-bg/80 hover:bg-accent/25 focus-visible:outline-none focus-visible:bg-accent/35 transition-colors"
            style={{
              left: 'calc((100% - 6px) * var(--split-ratio))',
            }}
          >
            <span className="w-[2px] h-10 rounded-full bg-[var(--aether-border-strong)] group-hover:bg-accent transition-colors" />
          </div>
        )}

        {/* Dynamic-offset Reader View mounted cleanly inside viewport */}
        <Suspense fallback={null}>{readerContent && <ReaderOverlay />}</Suspense>
      </div>
    </main>
  );

  return (
    <div
      style={{ '--aether-left-offset': `${viewportLeft}px` } as React.CSSProperties}
      className={`unified-frame flex flex-col w-full h-full text-chrome overflow-hidden ${
        settings.compactMode ? 'compact-mode' : ''
      }`}
    >
      {isPrivateMode && !isFullScreen && (
        <div
          aria-hidden="true"
          data-private-hairline="true"
          className="h-[2px] w-full shrink-0 bg-gradient-to-r from-violet-600 via-purple-500 to-indigo-500 pointer-events-none"
        />
      )}
      <TorConnectReloader />
      <AutofillToastWatcher />
      <PerfTelemetryWatcher isFullScreen={isFullScreen} />
      <ShellShortcutController />
      <OverlayCutoutSync
        hasVisibleWebTab={hasVisibleWebTab}
        hasReaderContent={readerContent !== null}
        hasRegionCapture={regionCaptureOpen}
        hasStaticFloatingUi={hasStaticFloatingUi}
        showBookmarksBar={settings.showBookmarksBar}
        sidebarPanel={`${sidebarPanel}:${sidebarAppState.open ? sidebarAppState.width : 0}`}
        verticalTabsCollapsed={verticalTabsCollapsed}
        tabLayout={settings.tabLayout}
        chromeStyle={effectiveChromeStyle}
        zenMode={zenMode}
        splitViewEnabled={isSplitActive}
        splitViewRatio={splitRatio}
        isFullScreen={isFullScreen}
        viewportRef={viewportRef}
        viewportEl={viewportEl}
        overlayRegionRef={overlayRegionRef}
        bookmarksRegionRef={bookmarksRegionRef}
        toolbarRegionRef={toolbarRegionRef}
        verticalRegionRef={verticalRegionRef}
        radiusCacheRef={radiusCacheRef}
      />
      {/* Unified shell tree: <main> / viewportRef stay mounted across layout, fullscreen, and Zen transitions */}
      <div
        className={`flex flex-1 min-h-0 overflow-hidden ${
          useVerticalAura && useFramedCanvas ? 'p-2 gap-2' : ''
        }`}
      >
        {useVerticalAura && (
          <div ref={verticalRegionRef} className="contents">
            <VerticalTabBar />
          </div>
        )}
        <div
          className={`flex-1 min-w-0 h-full flex flex-col overflow-hidden ${
            useVerticalAura ? 'gap-1.5' : ''
          }`}
        >
          {!hideChrome && !zenMode && (
            <>
              {useVerticalAura ? (
                <div ref={toolbarRegionRef} className="contents">
                  <AuraCaptionBar />
                </div>
              ) : useIslandHeader ? (
                <div ref={toolbarRegionRef} className="contents">
                  <UnifiedIslandBar />
                </div>
              ) : (
                <div ref={toolbarRegionRef} className="contents">
                  <Titlebar />
                  <Toolbar />
                </div>
              )}
              {settings.showBookmarksBar && (
                <div ref={bookmarksRegionRef} className="contents">
                  <BookmarksBar />
                </div>
              )}
              <SplitViewBar />
              <Suspense fallback={null}>{findBarOpen && <FindBar />}</Suspense>
            </>
          )}

          <ShellBanners edgeToEdge={edgeToEdge} />

          {/* Main Content Area: Toggleable Glass Drawer / Vertical Rail + Framed Rounded Stage + Companion Sidebar */}
          <div
            className={`flex flex-1 min-h-0 overflow-hidden ${
              useVerticalAura
                ? 'gap-2'
                : useFramedCanvas
                  ? 'px-2 pb-2 pt-1 gap-2'
                  : ''
            }`}
          >
            {!edgeToEdge && !useVerticalAura && useIslandHeader && glassDrawerOpen && (
              <GlassDrawer />
            )}
            {!edgeToEdge && !useVerticalAura && settings.tabLayout === 'vertical' && (
              <div ref={verticalRegionRef} className="contents">
                <VerticalTabBar />
              </div>
            )}
            {stageMainContent}
            {!edgeToEdge && <Sidebar />}
          </div>
        </div>
      </div>

      {/* Conditionally Mounted & Lazy-Loaded Overlays, Popovers & Modals (Zero wasted mounts!) */}
      <div ref={overlayRegionRef} className="contents">
        <div id="aether-floating-layer" className="contents" />
        <Suspense fallback={null}>
          {!isFullScreen && (
            <>
              {activePopover === 'site-info' && <SiteInfoPopover />}
              {activePopover === 'shield' && <ShieldPopover />}
              {activePopover === 'eco' && <EcoPopover />}
              {activePopover === 'tunnel' && <TunnelPopover />}
              {activePopover === 'workspace' && <WorkspacePopover />}
              {activePopover === 'menu' && <BrowserMenuPopover />}
              {activePopover === 'tab-search' && <TabSearchPopover />}
              {activePopover === 'translate' && <TranslatePopover />}
              {activePopover === 'boost' && <BoostPopover />}
              {activePopover === 'focus-timer' && <FocusTimerPopover />}
              {activePopover === 'media' && <MediaHubPopover />}
              {activePopover === 'screenshot' && <ScreenshotPopover />}
              {activePopover === 'password' && <PasswordPopover />}
              {activePopover === 'downloads' && <DownloadsPopover />}
              {activePopover === 'control-center' && <ControlCenterPopover />}
              {qrModalOpen && <QrCodeModal />}
              {regionCaptureOpen && <RegionCaptureOverlay viewportRef={viewportRef} />}
              {visualSwitcherOpen && <VisualTabSwitcher />}
              {clearDataModalOpen && <ClearDataModal />}
              {commandPaletteOpen && <CommandPalette />}
              {tabContextMenu && <TabContextMenu />}
              {hydrated && settings.onboardingCompleted === false && <OnboardingModal />}
              <PermissionPromptRegion isFullScreen={isFullScreen} />
              <UpdateBannerRegion isFullScreen={isFullScreen} />
            </>
          )}
        </Suspense>

        {/* Zen Mode 2.0 Floating Hover Command Island */}
        {!isFullScreen && zenMode && <ZenCommandIsland />}

        {/* Mouse Gesture HUD */}
        <MouseGestureOverlay isFullScreen={isFullScreen} />

        {/* Isolated Bottom-Left Link Hover Status Pill */}
        {!isFullScreen && <StatusBarPill />}

        {/* Compact Inline Vault Autofill Pill/Banner */}
        <InlineAutofillBanner isFullScreen={isFullScreen} />

        {/* Lightweight Bottom-Right Toast Stack */}
        {!isFullScreen && <ToastContainer />}
      </div>
    </div>
  );
};

const LocalizedErrorBoundary: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const { t } = useI18n();
  return (
    <ErrorBoundary
      title={t('error.genericTitle')}
      description={t('error.genericDesc')}
      reloadLabel={t('toolbar.reload')}
    >
      {children}
    </ErrorBoundary>
  );
};

export const App: React.FC = () => (
  <ErrorBoundary>
    <BrowserProvider>
      <I18nProvider>
        <LocalizedErrorBoundary>
          <BrowserShell />
        </LocalizedErrorBoundary>
      </I18nProvider>
    </BrowserProvider>
  </ErrorBoundary>
);

export default App;
