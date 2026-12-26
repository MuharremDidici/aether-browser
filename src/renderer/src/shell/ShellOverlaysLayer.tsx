import React, { Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Route, X } from 'lucide-react';
import type { SpaceRouteEventPayload } from '@shared/types';
import type { ActivePopover, TabContextMenuState } from '../store/types';
import { useApi, useFullscreenState, useTabsList, useToast } from '../store/useBrowserStore';
import { hasActiveFocusTrap } from '../hooks/useFocusTrap';
import { createTl, useI18n } from '../i18n';
import { getHostname, isSafeNavigationUrl } from '../utils/format';
import { getLocalizedWorkspaceName } from '../utils/workspace';
import { logIgnoredError } from '../utils/logIgnoredError';
import { ToastContainer } from '../components/ToastContainer';
import { CapabilityGate } from '../store/CapabilityGate';
import { ChromeErrorBoundary } from './ChromeErrorBoundary';
import {
  BoostPopover,
  BrowserMenuPopover,
  ClearDataModal,
  CommandPalette,
  ControlCenterPopover,
  DownloadsPopover,
  EcoPopover,
  FindBar,
  FocusTimerPopover,
  GlanceOverlay,
  MediaHubPopover,
  MouseGestureOverlay,
  OnboardingModal,
  PasswordPopover,
  QrCodeModal,
  RegionCaptureOverlay,
  ScreenshotPopover,
  ShieldPopover,
  SiteInfoPopover,
  TabContextMenu,
  TabSearchPopover,
  TranslatePopover,
  TunnelPopover,
  VisualTabSwitcher,
  WorkspacePopover,
  ZenCommandIsland,
} from './lazyComponents';
import {
  CheckpointModalRegion,
  InlineAutofillRegion,
  PermissionPromptRegion,
  StatusBarPill,
  UpdateBannerRegion,
} from './ShellRegions';
import { FullscreenChromeOverlay } from './FullscreenChromeOverlay';

type SpaceRoutePromptPayload = SpaceRouteEventPayload & {
  sourceWorkspaceId?: string;
  targetWorkspaceName?: string;
};

const SpaceRoutePromptRegion: React.FC<{ isFullScreen: boolean }> = React.memo(
  ({ isFullScreen }) => {
    const api = useApi();
    const { workspaces } = useTabsList();
    const { showToast } = useToast();
    const { t } = useI18n();
    const tl = useMemo(() => createTl(t), [t]);
    const [prompt, setPrompt] = useState<SpaceRoutePromptPayload | null>(null);
    const [busy, setBusy] = useState(false);

    const workspacesRef = useRef(workspaces);
    const tRef = useRef(t);
    const tlRef = useRef(tl);
    useLayoutEffect(() => {
      workspacesRef.current = workspaces;
      tRef.current = t;
      tlRef.current = tl;
    });

    useEffect(() => {
      const unsubPrompt = api.on.spaceRoutePrompt?.((raw) => {
        if (!raw?.tabId || !raw?.targetWorkspaceId || !raw?.url) return;
        setPrompt(raw as SpaceRoutePromptPayload);
      });
      const unsubRouted = api.on.spaceRouted?.((raw) => {
        if (!raw?.targetWorkspaceId || !raw?.url) return;
        const targetWs = workspacesRef.current.find((w) => w.id === raw.targetWorkspaceId);
        const name =
          raw.targetWorkspaceName?.trim() ||
          (targetWs ? getLocalizedWorkspaceName(targetWs, tRef.current) : raw.targetWorkspaceId);
        const safeUrl = isSafeNavigationUrl(raw.url) ? raw.url : '';
        const host = safeUrl ? getHostname(safeUrl) || safeUrl : raw.url;
        showToast(
          tlRef.current('spaces.routedToast', `Routed ${host} to ${name}`, { host, name }),
          'info'
        );
      });
      return () => {
        unsubPrompt?.();
        unsubRouted?.();
      };
    }, [api, showToast]);

    useEffect(() => {
      if (isFullScreen || !prompt) return;
      const onKeyDown = (e: KeyboardEvent) => {
        if (e.key !== 'Escape' || e.defaultPrevented || busy || hasActiveFocusTrap()) return;
        e.preventDefault();
        setPrompt(null);
      };
      window.addEventListener('keydown', onKeyDown);
      return () => window.removeEventListener('keydown', onKeyDown);
    }, [isFullScreen, prompt, busy]);

    useEffect(() => {
      if (typeof window !== 'undefined') {
        window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
      }
    }, [prompt, isFullScreen]);

    const handleStayHere = useCallback(() => {
      if (busy) return;
      setPrompt(null);
    }, [busy]);

    const mountedRef = useRef(true);
    useEffect(() => {
      mountedRef.current = true;
      return () => {
        mountedRef.current = false;
      };
    }, []);

    const handleSwitchSpace = useCallback(async () => {
      if (!prompt || busy) return;
      const { tabId, targetWorkspaceId, sourceWorkspaceId } = prompt;
      setBusy(true);
      let moved = false;
      try {
        await api.tabs.moveToWorkspace(tabId, targetWorkspaceId);
        moved = true;
        await api.workspaces.switch(targetWorkspaceId, tabId);
        if (mountedRef.current) {
          setPrompt(null);
        }
      } catch (err) {
        logIgnoredError('SpaceRoutePromptRegion.switchSpace', err);
        let rolledBack = false;
        if (moved && sourceWorkspaceId && sourceWorkspaceId !== targetWorkspaceId) {
          try {
            await api.tabs.moveToWorkspace(tabId, sourceWorkspaceId);
            rolledBack = true;
          } catch (rollbackErr) {
            logIgnoredError('SpaceRoutePromptRegion.rollbackMove', rollbackErr);
          }
        }
        if (mountedRef.current) {
          if (moved && !rolledBack) {
            setPrompt(null);
          }
          showToast(t('common.actionFailed'), 'error');
        }
      } finally {
        if (mountedRef.current) {
          setBusy(false);
        }
      }
    }, [api, prompt, busy, showToast, t]);

    if (isFullScreen || !prompt) return null;

    const targetWs = workspaces.find((w) => w.id === prompt.targetWorkspaceId);
    const targetName =
      prompt.targetWorkspaceName?.trim() ||
      (targetWs ? getLocalizedWorkspaceName(targetWs, t) : prompt.targetWorkspaceId);
    const safeUrl = isSafeNavigationUrl(prompt.url) ? prompt.url : '';
    const displayHost = safeUrl ? getHostname(safeUrl) || safeUrl : prompt.url;

    return (
      <div
        role="region"
        aria-live="polite"
        aria-label={tl('spaces.routePromptAria', 'Switch Space confirmation')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        style={{ insetInlineEnd: 'calc(var(--aether-sidebar-offset, 0px) + 16px)' }}
        className="aether-pop-in fixed bottom-24 z-chromeOverlay w-[348px] max-w-[calc(100vw-24px)] rounded-ae-xl bg-tonal-surface-low border border-chrome shadow-ae-modal p-3.5 space-y-2.5"
      >
        <div className="flex items-start gap-2.5">
          <div className="w-7 h-7 rounded-ae-md bg-tonal-teal-soft text-tonal-on-teal-soft flex items-center justify-center shrink-0 mt-0.5">
            <Route className="w-3.5 h-3.5" />
          </div>
          <div className="min-w-0 flex-1">
            <p className="text-caption font-semibold text-chrome leading-snug">
              {tl('spaces.routePromptTitle', `Open in ${targetName}?`, { name: targetName })}
            </p>
            <p className="text-caption text-chrome-muted mt-0.5 font-mono truncate">
              {displayHost}
            </p>
          </div>
          <button
            type="button"
            disabled={busy}
            aria-label={t('common.close')}
            onClick={handleStayHere}
            className="btn-ghost w-6 h-6 shrink-0"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
        <div className="flex items-center justify-end gap-1.5">
          <button
            type="button"
            disabled={busy}
            onClick={handleStayHere}
            className="aether-btn-secondary px-2.5 py-1 rounded-ae-md text-caption font-medium"
          >
            {tl('spaces.routePromptStay', 'Stay Here')}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleSwitchSpace()}
            className="inline-flex items-center justify-center px-3 py-1 rounded-ae-md bg-tonal-indigo text-tonal-on-indigo text-caption font-semibold hover:opacity-95 disabled:opacity-50"
          >
            {tl('spaces.routePromptSwitch', 'Switch Space')}
          </button>
        </div>
      </div>
    );
  }
);
SpaceRoutePromptRegion.displayName = 'SpaceRoutePromptRegion';

export interface ShellOverlaysLayerProps {
  overlayRegionRef: React.RefObject<HTMLDivElement | null>;
  viewportRef: React.RefObject<HTMLDivElement | null>;
  isFullScreen: boolean;
  fullscreenChromeRevealed: boolean;
  setFullscreenChromeRevealed: React.Dispatch<React.SetStateAction<boolean>>;
  useVerticalAura: boolean;
  useIslandHeader: boolean;
  zenMode: boolean;
  findBarOpen: boolean;
  activePopover: ActivePopover;
  qrModalOpen: boolean;
  regionCaptureOpen: boolean;
  visualSwitcherOpen: boolean;
  clearDataModalOpen: boolean;
  commandPaletteOpen: boolean;
  tabContextMenu: TabContextMenuState | null;
  showOnboarding: boolean;
  mouseGesturesEnabled: boolean;
  hasVisibleWebTab: boolean;
  hasBlockingOverlay: boolean;
  glanceOpen?: boolean;
}

export const ShellOverlaysLayer: React.FC<ShellOverlaysLayerProps> = React.memo(
  ({
    overlayRegionRef,
    viewportRef,
    isFullScreen,
    fullscreenChromeRevealed,
    setFullscreenChromeRevealed,
    useVerticalAura,
    useIslandHeader,
    zenMode,
    findBarOpen,
    activePopover,
    qrModalOpen,
    regionCaptureOpen,
    visualSwitcherOpen,
    clearDataModalOpen,
    commandPaletteOpen,
    tabContextMenu,
    showOnboarding,
    mouseGesturesEnabled,
    hasVisibleWebTab,
    hasBlockingOverlay,
    glanceOpen = false,
  }) => {
    const { isFullscreen: htmlFullscreen } = useFullscreenState();
    const effectiveFullScreen = isFullScreen || htmlFullscreen;
    const allowChromeOverlays = !isFullScreen || fullscreenChromeRevealed;
    const keepFullscreenChromePinned = activePopover !== 'none' || tabContextMenu !== null;

    return (
      <div ref={overlayRegionRef} className="contents">
        {/* Fullscreen (F11) top-edge hover reveal, dismissible F11 hint, and floating FindBar */}
        <FullscreenChromeOverlay
          isFullScreen={isFullScreen}
          chromeRevealed={fullscreenChromeRevealed}
          setChromeRevealed={setFullscreenChromeRevealed}
          useVerticalAura={useVerticalAura}
          useIslandHeader={useIslandHeader}
          pinned={keepFullscreenChromePinned}
        />

        {/* Zen Mode Floating FindBar when Ctrl+F is triggered while top chrome is hidden */}
        {!isFullScreen && zenMode && findBarOpen && (
          <div
            data-aether-cutout="true"
            data-cutout-interactive="true"
            className="fixed top-3 end-3 z-omnibox rounded-ae-xl border border-chrome-strong shadow-ae-modal overflow-hidden"
          >
            <ChromeErrorBoundary scope="zen-findbar">
              <Suspense fallback={null}>
                <FindBar />
              </Suspense>
            </ChromeErrorBoundary>
          </div>
        )}

        {/* Zen Mode 2.0 Floating Hover Command Island */}
        <ChromeErrorBoundary scope="zen-island">
          <Suspense fallback={null}>{!isFullScreen && zenMode && <ZenCommandIsland />}</Suspense>
        </ChromeErrorBoundary>

        {/* Mouse Gesture HUD capped at z-chromeOverlay tier (35) */}
        {mouseGesturesEnabled && (
          <div className="fixed inset-0 pointer-events-none z-chromeOverlay">
            <Suspense fallback={null}>
              <MouseGestureOverlay isFullScreen={effectiveFullScreen} />
            </Suspense>
          </div>
        )}

        {/* Isolated Bottom-Left Link Hover Status Pill */}
        {!effectiveFullScreen && (
          <StatusBarPill
            hasVisibleWebTab={hasVisibleWebTab}
            hasBlockingOverlay={hasBlockingOverlay}
          />
        )}

        {/* Compact Inline Vault Autofill Pill/Banner */}
        <InlineAutofillRegion isFullScreen={effectiveFullScreen} />

        {/* Space Auto-Router Ask confirmation card (stacks above ToastContainer offset) */}
        <SpaceRoutePromptRegion isFullScreen={effectiveFullScreen} />

        {/* Floating portal container mounted AFTER chrome overlays (DES-02); only ToastContainer stays above */}
        <div id="aether-floating-layer" className="contents" />

        <ChromeErrorBoundary scope="overlays-popovers" resetKey={activePopover}>
          <Suspense fallback={null}>
            {/* CommandPalette, TabSearchPopover and TranslatePopover remain accessible in F11 Fullscreen */}
            {commandPaletteOpen && <CommandPalette />}
            {activePopover === 'tab-search' && <TabSearchPopover />}
            {activePopover === 'translate' && <TranslatePopover />}

            {allowChromeOverlays && (
              <>
                {activePopover === 'site-info' && <SiteInfoPopover />}
                {activePopover === 'shield' && <ShieldPopover />}
                {activePopover === 'eco' && <EcoPopover />}
                {activePopover === 'tunnel' && <TunnelPopover />}
                {activePopover === 'workspace' && <WorkspacePopover />}
                {activePopover === 'menu' && <BrowserMenuPopover />}
                {activePopover === 'boost' && <BoostPopover />}
                {activePopover === 'focus-timer' && <FocusTimerPopover />}
                {activePopover === 'media' && <MediaHubPopover />}
                {activePopover === 'screenshot' && <ScreenshotPopover />}
                {activePopover === 'password' && <PasswordPopover />}
                {activePopover === 'downloads' && <DownloadsPopover />}
                {activePopover === 'control-center' && <ControlCenterPopover />}
                {regionCaptureOpen && <RegionCaptureOverlay viewportRef={viewportRef} />}
                {tabContextMenu && <TabContextMenu />}
                {glanceOpen && (
                  <CapabilityGate feature="glanceEnabled">
                    <GlanceOverlay />
                  </CapabilityGate>
                )}
                {showOnboarding && <OnboardingModal />}
                {!htmlFullscreen && <UpdateBannerRegion />}
              </>
            )}
          </Suspense>
        </ChromeErrorBoundary>

        {/* Critical prompts and user modals stay mounted even in F11 Fullscreen (UX-01), each isolated */}
        <ChromeErrorBoundary scope="modal-qr" resetKey={qrModalOpen ? 'open' : 'closed'}>
          <Suspense fallback={null}>{qrModalOpen && <QrCodeModal />}</Suspense>
        </ChromeErrorBoundary>
        <ChromeErrorBoundary
          scope="modal-visual-switcher"
          resetKey={visualSwitcherOpen ? 'open' : 'closed'}
        >
          <Suspense fallback={null}>{visualSwitcherOpen && <VisualTabSwitcher />}</Suspense>
        </ChromeErrorBoundary>
        <ChromeErrorBoundary
          scope="modal-clear-data"
          resetKey={clearDataModalOpen ? 'open' : 'closed'}
        >
          <Suspense fallback={null}>{clearDataModalOpen && <ClearDataModal />}</Suspense>
        </ChromeErrorBoundary>
        <ChromeErrorBoundary
          scope="modal-checkpoint"
          resetKey={effectiveFullScreen ? 'fs' : 'win'}
        >
          <Suspense fallback={null}>
            <CheckpointModalRegion />
          </Suspense>
        </ChromeErrorBoundary>
        <ChromeErrorBoundary
          scope="modal-permission"
          resetKey={effectiveFullScreen ? 'fs' : 'win'}
        >
          <Suspense fallback={null}>
            <PermissionPromptRegion />
          </Suspense>
        </ChromeErrorBoundary>

        {/* Lightweight Bottom-Right Toast Stack (always mounted even in F11 Fullscreen, UX-01) */}
        <ToastContainer />
      </div>
    );
  }
);
ShellOverlaysLayer.displayName = 'ShellOverlaysLayer';
