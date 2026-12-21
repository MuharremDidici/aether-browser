import React, { Suspense } from 'react';
import type { ActivePopover, TabContextMenuState } from '../store/types';
import { ToastContainer } from '../components/ToastContainer';
import { CapabilityGate } from '../store/CapabilityGate';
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
    return (
      <div ref={overlayRegionRef} className="contents">
        <div id="aether-floating-layer" className="contents" />
        <Suspense fallback={null}>
          {/* CommandPalette, TabSearchPopover and TranslatePopover remain accessible in F11 Fullscreen */}
          {commandPaletteOpen && <CommandPalette />}
          {activePopover === 'tab-search' && <TabSearchPopover />}
          {activePopover === 'translate' && <TranslatePopover />}

          {!isFullScreen && (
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
              {qrModalOpen && <QrCodeModal />}
              {regionCaptureOpen && <RegionCaptureOverlay viewportRef={viewportRef} />}
              {visualSwitcherOpen && <VisualTabSwitcher />}
              {clearDataModalOpen && <ClearDataModal />}
              {tabContextMenu && <TabContextMenu />}
              {glanceOpen && (
                <CapabilityGate feature="glanceEnabled">
                  <GlanceOverlay />
                </CapabilityGate>
              )}
              <CheckpointModalRegion />
              {showOnboarding && <OnboardingModal />}
              <PermissionPromptRegion isFullScreen={isFullScreen} />
              <UpdateBannerRegion isFullScreen={isFullScreen} />
            </>
          )}
        </Suspense>

        {/* Fullscreen (F11) top-edge hover reveal, dismissible F11 hint, and floating FindBar */}
        <FullscreenChromeOverlay
          isFullScreen={isFullScreen}
          chromeRevealed={fullscreenChromeRevealed}
          setChromeRevealed={setFullscreenChromeRevealed}
          useVerticalAura={useVerticalAura}
          useIslandHeader={useIslandHeader}
        />

        {/* Zen Mode Floating FindBar when Ctrl+F is triggered while top chrome is hidden */}
        {!isFullScreen && zenMode && findBarOpen && (
          <div
            data-aether-cutout="true"
            data-cutout-interactive="true"
            className="fixed top-3 right-3 z-omnibox rounded-xl border border-chrome-strong shadow-[var(--aether-shadow-modal)] overflow-hidden"
          >
            <Suspense fallback={null}>
              <FindBar />
            </Suspense>
          </div>
        )}

        {/* Zen Mode 2.0 Floating Hover Command Island */}
        <Suspense fallback={null}>{!isFullScreen && zenMode && <ZenCommandIsland />}</Suspense>

        {/* Mouse Gesture HUD (lazy-loaded only when gestures are enabled) */}
        {mouseGesturesEnabled && (
          <Suspense fallback={null}>
            <MouseGestureOverlay isFullScreen={isFullScreen} />
          </Suspense>
        )}

        {/* Isolated Bottom-Left Link Hover Status Pill */}
        {!isFullScreen && (
          <StatusBarPill
            hasVisibleWebTab={hasVisibleWebTab}
            hasBlockingOverlay={hasBlockingOverlay}
          />
        )}

        {/* Compact Inline Vault Autofill Pill/Banner */}
        <InlineAutofillRegion isFullScreen={isFullScreen} />

        {/* Lightweight Bottom-Right Toast Stack */}
        {!isFullScreen && <ToastContainer />}
      </div>
    );
  }
);
ShellOverlaysLayer.displayName = 'ShellOverlaysLayer';
