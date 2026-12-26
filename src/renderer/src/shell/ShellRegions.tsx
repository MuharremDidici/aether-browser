import React, { Suspense, useCallback, useEffect, useRef, useState } from 'react';
import type { CheckpointChallenge } from '@shared/types';
import {
  useActiveTab,
  useApi,
  useAppUpdate,
  useAutofillOverlay,
  useCapabilities,
  usePermissionPrompt,
  usePopoverState,
  useSidebarState,
  useStatusBar,
  useTabsList,
  useToast,
  useTunnel,
  useVaultAutofill,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useLatestRef } from '../hooks/useLatestRef';
import { logIgnoredError } from '../utils/logIgnoredError';
import { isInternalUrl } from '../utils/format';
import { ChromeErrorBoundary } from './ChromeErrorBoundary';
import {
  CheckpointModal,
  InlineAutofillBanner,
  PermissionPromptBanner,
  ShellBanners,
  UpdateBanner,
} from './lazyComponents';

/**
 * Isolated StatusBar pill so link-hover updates never re-render the browser shell.
 * Only attaches cutout attributes when a live web tab is visible and no blocking overlay
 * hides the child WebView2, avoiding needless cutout churn when hidden or on internal pages.
 */
export const StatusBarPill: React.FC<{
  hasVisibleWebTab?: boolean;
  hasBlockingOverlay?: boolean;
}> = React.memo(({ hasVisibleWebTab = true, hasBlockingOverlay = false }) => {
  const { statusBarText } = useStatusBar();
  const trimmed = statusBarText.trim();
  if (!trimmed) return null;
  const needsCutout = hasVisibleWebTab && !hasBlockingOverlay;
  return (
    <div
      data-aether-cutout={needsCutout ? 'true' : undefined}
      data-aether-cutout-persistent={needsCutout ? 'true' : undefined}
      style={{ insetInlineStart: 'calc(var(--aether-left-offset, 0px) + 8px)' }}
      className="fixed bottom-2 z-chromeOverlay max-w-[60vw] px-2.5 py-0.5 rounded-ae-md bg-chrome-surface border border-chrome text-caption text-chrome-muted truncate pointer-events-none shadow-ae-rest"
    >
      {trimmed}
    </div>
  );
});
StatusBarPill.displayName = 'StatusBarPill';

/** Isolated Tor-connection reload watcher so tunnel status ticks never re-render BrowserShell. */
export const TorConnectReloader: React.FC = React.memo(() => {
  const api = useApi();
  const { tunnelStatus } = useTunnel();
  const { activeTab } = useActiveTab();
  const activeTabRef = useLatestRef(activeTab);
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
      api.tabs.reload(currentTab.id, true).catch((err) => logIgnoredError('TorConnectReloader.reload', err));
    }
  }, [api, tunnelStatus.state, tunnelStatus.mode]);

  return null;
});
TorConnectReloader.displayName = 'TorConnectReloader';

/** Isolated autofill toast watcher so vault autofill ticks never re-render BrowserShell. */
export const AutofillToastWatcher: React.FC = React.memo(() => {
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
export const UpdateBannerRegion: React.FC<{ isFullScreen?: boolean }> = React.memo(
  ({ isFullScreen = false }) => {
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
  }
);
UpdateBannerRegion.displayName = 'UpdateBannerRegion';

/** Isolated permission prompt slot so prompt queue changes never re-render BrowserShell. */
export const PermissionPromptRegion: React.FC<{ isFullScreen?: boolean }> = React.memo(
  ({ isFullScreen = false }) => {
    const { currentPrompt } = usePermissionPrompt();
    if (isFullScreen || !currentPrompt) return null;
    return (
      <ChromeErrorBoundary scope="permission-prompt" resetKey={currentPrompt.requestId}>
        <PermissionPromptBanner />
      </ChromeErrorBoundary>
    );
  }
);
PermissionPromptRegion.displayName = 'PermissionPromptRegion';

/**
 * Lightweight pilot checkpoint listener so CheckpointModal (and ModalShell) never load
 * or call `api.pilot.getStatus()` on cold start unless a real checkpoint event arrives.
 */
export const CheckpointModalRegion: React.FC = React.memo(() => {
  const api = useApi();
  const capabilities = useCapabilities();
  const [challenge, setChallenge] = useState<CheckpointChallenge | null>(null);
  const aiEnabled = capabilities.aiPosture !== 'pure';

  useEffect(() => {
    if (!aiEnabled) {
      setChallenge(null);
      return;
    }
    const unsub = api.on.pilotCheckpoint?.((next) => {
      setChallenge(next ?? null);
    });
    return () => {
      unsub?.();
    };
  }, [api, aiEnabled]);

  const handleResolved = useCallback(() => {
    setChallenge(null);
  }, []);

  if (!aiEnabled || !challenge) return null;
  return (
    <ChromeErrorBoundary scope="checkpoint-modal" resetKey={challenge.id}>
      <Suspense fallback={null}>
        <CheckpointModal challenge={challenge} onResolved={handleResolved} />
      </Suspense>
    </ChromeErrorBoundary>
  );
});
CheckpointModalRegion.displayName = 'CheckpointModalRegion';

/** Isolated inline autofill slot so lazy InlineAutofillBanner only loads when a prompt is active. */
export const InlineAutofillRegion: React.FC<{ isFullScreen: boolean }> = React.memo(
  ({ isFullScreen }) => {
    const { inlineAutofillPrompt } = useVaultAutofill();
    if (isFullScreen || !inlineAutofillPrompt) return null;
    return (
      <Suspense fallback={null}>
        <InlineAutofillBanner isFullScreen={isFullScreen} />
      </Suspense>
    );
  }
);
InlineAutofillRegion.displayName = 'InlineAutofillRegion';

/** Isolated telemetry toggle watcher so perf panel checks stay out of BrowserShell. */
export const PerfTelemetryWatcher: React.FC<{ isFullScreen: boolean }> = React.memo(
  ({ isFullScreen }) => {
    const api = useApi();
    const { activeTab } = useActiveTab();
    const { activePopover } = usePopoverState();
    const { sidebarPanel, glassDrawerOpen = false } = useSidebarState();
    const prevTelemetryActiveRef = useRef(false);
    const isPerfOpen =
      Boolean(activeTab?.url?.toLowerCase().startsWith('aether://performance')) ||
      activePopover === 'eco' ||
      activePopover === 'control-center' ||
      sidebarPanel === 'performance' ||
      (glassDrawerOpen && !isFullScreen);

    useEffect(() => {
      if (prevTelemetryActiveRef.current === isPerfOpen) return;
      prevTelemetryActiveRef.current = isPerfOpen;
      api.performance.setTelemetryActive(isPerfOpen).catch((err) => logIgnoredError('PerfTelemetryWatcher.setTelemetryActive', err));
    }, [api, isPerfOpen]);

    return null;
  }
);
PerfTelemetryWatcher.displayName = 'PerfTelemetryWatcher';

/** Isolated banners slot so lazy ShellBanners only loads when an error/crash/unresponsive banner is active. */
export const ShellBannersRegion: React.FC<{ edgeToEdge: boolean }> = React.memo(
  ({ edgeToEdge }) => {
    const api = useApi();
    const { tabs, uncleanShutdown, bootstrapError } = useTabsList();
    const { activeTab } = useActiveTab();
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

    const handleDismissHungTab = useCallback((tabId: string) => {
      setUnresponsiveTabIds((prev) => prev.filter((id) => id !== tabId));
    }, []);

    const showHungTabBanner = Boolean(
      !edgeToEdge && activeTab && unresponsiveTabIds.includes(activeTab.id)
    );
    const showCrashBanner = Boolean(!edgeToEdge && uncleanShutdown);
    const showBootstrapBanner = Boolean(bootstrapError);

    if (!showBootstrapBanner && !showHungTabBanner && !showCrashBanner) {
      return null;
    }

    return (
      <Suspense fallback={null}>
        <ShellBanners
          edgeToEdge={edgeToEdge}
          unresponsiveTabIds={unresponsiveTabIds}
          onDismissHungTab={handleDismissHungTab}
        />
      </Suspense>
    );
  }
);
ShellBannersRegion.displayName = 'ShellBannersRegion';
