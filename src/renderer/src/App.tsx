import React, { Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { SplitPaneSlot } from '@shared/types';
import {
  BrowserProvider,
  useActiveTab,
  useApi,
  useFindBarState,
  useGlanceState,
  useModalOverlayState,
  useOmniboxOverlayDispatch,
  useOverlayActions,
  usePopoverState,
  useSettingsCore,
  useSidebarApp,
  useSidebarState,
  useTabsList,
  useWindowState,
} from './store/useBrowserStore';
import { I18nProvider, useI18n } from './i18n';
import { ErrorBoundary } from './components/ErrorBoundary';
import { UnifiedIslandBar } from './components/UnifiedIslandBar';
import { Sidebar } from './components/Sidebar';
import { isInternalUrl } from './utils/format';
import { logIgnoredError } from './utils/logIgnoredError';
import { isSplitViewShowingForTab } from './utils/splitView';
import { ChromeErrorBoundary } from './shell/ChromeErrorBoundary';
import {
  AuraCaptionBar,
  BookmarksBar,
  FindBar,
  GlassDrawer,
  SplitViewBar,
  Titlebar,
  Toolbar,
  VerticalTabBar,
} from './shell/lazyComponents';
import {
  AutofillToastWatcher,
  PerfTelemetryWatcher,
  ShellBannersRegion,
  TorConnectReloader,
} from './shell/ShellRegions';
import { ShellShortcutController } from './shell/ShellShortcutController';
import { OverlayCutoutSync } from './shell/OverlayCutoutSync';
import { SplitViewStage } from './shell/SplitViewStage';
import { ShellOverlaysLayer } from './shell/ShellOverlaysLayer';
import { useChromeInsetsSync } from './shell/useChromeInsetsSync';
import { useShellEffects } from './shell/useShellEffects';

export { ShellShortcutController };

const EMPTY_SPLIT_PANE_SLOTS: Array<{ tabId: string | null; paneIndex: number; tab: null }> = [];

const BrowserShell: React.FC = () => {
  const api = useApi();
  const { t } = useI18n();
  const { settings, hydrated } = useSettingsCore();
  const { windowState } = useWindowState();
  const { sidebarAppState } = useSidebarApp();
  const {
    tabs,
    activeWorkspace,
    activeWorkspaceId,
    lockedWorkspaceIds = [],
    splitView,
  } = useTabsList();
  const { activeTab } = useActiveTab();
  const omniboxDispatch = useOmniboxOverlayDispatch();
  const {
    sidebarPanel,
    verticalTabsCollapsed,
    glassDrawerOpen = false,
    setGlassDrawerOpen,
  } = useSidebarState();
  const { activePopover, setActivePopover } = usePopoverState();
  const {
    commandPaletteOpen,
    clearDataModalOpen,
    zenMode,
    visualSwitcherOpen,
    qrModalOpen,
    regionCaptureOpen,
    readerContent,
    tabContextMenu,
    hasOverlay,
  } = useModalOverlayState();
  const { findBarOpen, setFindBarOpen } = useFindBarState();
  const { glance } = useGlanceState();
  const {
    setCommandPaletteOpen,
    setClearDataModalOpen,
    setVisualSwitcherOpen,
    setQrModalOpen,
    setRegionCaptureOpen,
    setTabContextMenu,
  } = useOverlayActions();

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
  const [fullscreenChromeRevealed, setFullscreenChromeRevealed] = useState(false);

  const dismissFullscreenChrome = useCallback(() => {
    setFullscreenChromeRevealed(false);
  }, []);

  const isFullScreen = windowState.isFullScreen;
  const isSplitShowing = isSplitViewShowingForTab(splitView, activeTab?.id ?? null);
  const isSplitActive = isSplitShowing && !isFullScreen;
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

  const autoHideActive = Boolean(
    !edgeToEdge &&
      settings.tabLayout === 'vertical' &&
      settings.sidebarAutoHide &&
      effectiveChromeStyle !== 'classic'
  );
  const [autoHideRevealed, setAutoHideRevealed] = useState(false);

  useEffect(() => {
    if (!autoHideActive) {
      setAutoHideRevealed(false);
    }
  }, [autoHideActive]);

  useEffect(() => {
    if (!autoHideActive) return;
    return api.on.dismissOverlays(() => {
      setAutoHideRevealed(false);
    });
  }, [api, autoHideActive]);

  const isActiveWorkspaceLocked = Boolean(
    activeWorkspace?.lockedByBiometric ||
      (activeWorkspaceId && lockedWorkspaceIds.includes(activeWorkspaceId))
  );

  const { viewportLeft, scheduleSyncInsetsRef } = useChromeInsetsSync({
    api,
    viewportRef,
    viewportEl,
    isFullScreen,
    useFramedCanvas,
    glanceOpen: Boolean(glance?.open),
    triggers: [
      settings.tabLayout,
      effectiveChromeStyle,
      settings.framedCanvas,
      settings.showBookmarksBar,
      settings.compactMode,
      isSplitActive,
      splitView.layout,
      sidebarPanel,
      sidebarAppState.open,
      sidebarAppState.appId,
      sidebarAppState.width,
      verticalTabsCollapsed,
      glassDrawerOpen,
      useVerticalAura,
      findBarOpen,
      zenMode,
      windowState.isFullScreen,
      windowState.isMaximized,
      Boolean(glance?.open),
    ],
  });

  const chromeReadySentRef = useRef(false);
  useEffect(() => {
    if (chromeReadySentRef.current) return;
    chromeReadySentRef.current = true;
    api.window.chromeReady?.().catch((err) => logIgnoredError('App.chromeReady', err));
  }, [api]);

  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);

  useShellEffects({
    isFullScreen,
    isPrivateMode,
    micaBackdrop: Boolean(settings.micaBackdrop),
    ecoMode: settings.eco?.mode,
    setActivePopover,
    setCommandPaletteOpen,
    setClearDataModalOpen,
    setVisualSwitcherOpen,
    setQrModalOpen,
    setRegionCaptureOpen,
    setTabContextMenu,
    setFindBarOpen,
    setGlassDrawerOpen,
    setOmniboxDropdownOpen: omniboxDispatch.setOmniboxDropdownOpen,
  });

  const splitPaneSlots = useMemo(() => {
    if (!isSplitActive) return EMPTY_SPLIT_PANE_SLOTS;
    const rawPanes: SplitPaneSlot[] =
      splitView.panes && splitView.panes.length >= 2
        ? splitView.panes
        : [
            { tabId: splitView.leftTabId ?? null },
            { tabId: splitView.rightTabId ?? null },
          ];
    return rawPanes.map((slot, paneIndex) => ({
      ...slot,
      paneIndex,
      tab: slot.tabId ? tabs.find((t) => t.id === slot.tabId) ?? null : null,
    }));
  }, [isSplitActive, splitView.panes, splitView.leftTabId, splitView.rightTabId, tabs]);

  const leftSplitTab = useMemo(
    () =>
      isSplitActive && splitView.leftTabId
        ? tabs.find((tab) => tab.id === splitView.leftTabId) ?? null
        : null,
    [isSplitActive, splitView.leftTabId, tabs]
  );
  const rightSplitTab = useMemo(
    () =>
      isSplitActive && splitView.rightTabId
        ? tabs.find((tab) => tab.id === splitView.rightTabId) ?? null
        : null,
    [isSplitActive, splitView.rightTabId, tabs]
  );

  const showInternalPage = !activeTab || isInternalUrl(activeTab.url);
  const hasVisibleWebTab = isActiveWorkspaceLocked
    ? false
    : isSplitActive
      ? splitPaneSlots.some((slot) => slot.tab && !isInternalUrl(slot.tab.url))
      : Boolean(activeTab && !isInternalUrl(activeTab.url));

  // Reset cached border-radius values when theme or density mode changes
  useEffect(() => {
    radiusCacheRef.current = new WeakMap<HTMLElement, number>();
  }, [settings.theme, settings.compactMode]);

  const hasStaticFloatingUi =
    !isFullScreen &&
    (activePopover !== 'none' ||
      findBarOpen ||
      commandPaletteOpen ||
      clearDataModalOpen ||
      visualSwitcherOpen ||
      qrModalOpen ||
      regionCaptureOpen ||
      Boolean(glance?.open) ||
      tabContextMenu !== null ||
      (autoHideActive && autoHideRevealed));

  const showOnboarding = Boolean(hydrated && settings.onboardingCompleted === false);

  useLayoutEffect(() => {
    scheduleSyncInsetsRef.current();
    window.dispatchEvent(new CustomEvent('aether:sync-cutouts-now'));
  }, [
    autoHideActive,
    autoHideRevealed,
    isActiveWorkspaceLocked,
    isSplitShowing,
    splitView.layout,
    scheduleSyncInsetsRef,
  ]);

  return (
    <div
      data-has-web-tab={hasVisibleWebTab ? 'true' : 'false'}
      style={{ '--aether-left-offset': `${viewportLeft}px` } as React.CSSProperties}
      className={`unified-frame flex flex-col w-full h-full text-chrome overflow-hidden ${
        settings.compactMode ? 'compact-mode' : ''
      }`}
    >
      {isPrivateMode && !isFullScreen && (
        <div
          aria-hidden="true"
          data-private-hairline="true"
          className="h-[1px] w-full shrink-0 bg-[var(--aether-private-border)] pointer-events-none"
        />
      )}
      <TorConnectReloader />
      <AutofillToastWatcher />
      <PerfTelemetryWatcher isFullScreen={isFullScreen} />
      <ShellShortcutController
        fullscreenChromeRevealed={fullscreenChromeRevealed}
        onDismissFullscreenChrome={dismissFullscreenChrome}
      />
      <OverlayCutoutSync
        hasVisibleWebTab={hasVisibleWebTab}
        hasBlockingOverlay={hasOverlay}
        hasStaticFloatingUi={hasStaticFloatingUi}
        fullscreenChromeRevealed={fullscreenChromeRevealed}
        showBookmarksBar={settings.showBookmarksBar}
        sidebarPanel={`${sidebarPanel}:${sidebarAppState.open ? sidebarAppState.width : 0}`}
        verticalTabsCollapsed={verticalTabsCollapsed}
        tabLayout={settings.tabLayout}
        chromeStyle={effectiveChromeStyle}
        zenMode={zenMode}
        splitViewEnabled={isSplitActive}
        splitViewRatio={splitView.ratio}
        glanceOpen={Boolean(glance?.open)}
        sidebarAutoHide={autoHideActive}
        sidebarAutoHideRevealed={autoHideActive && autoHideRevealed}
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
          useVerticalAura && useFramedCanvas ? 'gap-2' : ''
        }`}
      >
        {useVerticalAura && (
          <div ref={verticalRegionRef} className="contents">
            {autoHideActive ? (
              <>
                {!autoHideRevealed && (
                  <button
                    type="button"
                    data-compact-autohide-trigger="true"
                    data-aether-cutout="true"
                    data-aether-cutout-persistent="true"
                    aria-label={t('tabs.expandVertical')}
                    onMouseEnter={() => setAutoHideRevealed(true)}
                    onFocus={() => setAutoHideRevealed(true)}
                    onClick={() => setAutoHideRevealed(true)}
                    className="fixed top-2 bottom-2 start-0 w-[6px] z-chromeOverlay bg-transparent border-0 p-0 focus-visible:w-2 focus-visible:bg-accent/50 focus-visible:outline-none"
                  />
                )}
                <div
                  data-compact-autohide="true"
                  data-compact-autohide-open={autoHideRevealed ? 'true' : 'false'}
                  data-aether-cutout={autoHideRevealed ? 'true' : undefined}
                  data-cutout-interactive={autoHideRevealed ? 'true' : undefined}
                  data-aether-cutout-suppress={!autoHideRevealed ? 'true' : undefined}
                  onMouseLeave={() => {
                    if (activePopover === 'none' && tabContextMenu === null) {
                      setAutoHideRevealed(false);
                    }
                  }}
                  onKeyDown={(e) => {
                    if (
                      e.key === 'Escape' &&
                      autoHideRevealed &&
                      !e.defaultPrevented &&
                      activePopover === 'none' &&
                      tabContextMenu === null
                    ) {
                      e.preventDefault();
                      e.stopPropagation();
                      setAutoHideRevealed(false);
                    }
                  }}
                  onBlur={(e) => {
                    if (
                      autoHideRevealed &&
                      activePopover === 'none' &&
                      tabContextMenu === null &&
                      !e.currentTarget.contains(e.relatedTarget as Node | null)
                    ) {
                      setAutoHideRevealed(false);
                    }
                  }}
                  className={`fixed start-0 z-popover flex rounded-ae-xl transition-opacity duration-ae-state ease-ae-out ${
                    useFramedCanvas ? 'top-2 bottom-2 ps-2' : 'top-1 bottom-1 ps-1'
                  } ${
                    autoHideRevealed
                      ? 'opacity-100 pointer-events-auto'
                      : 'opacity-0 pointer-events-none'
                  }`}
                >
                  <ChromeErrorBoundary scope="vertical-tab-bar">
                    <Suspense fallback={null}>
                      <VerticalTabBar />
                    </Suspense>
                  </ChromeErrorBoundary>
                </div>
              </>
            ) : (
              <div className={useFramedCanvas ? 'pt-0 pb-2 ps-2 h-full flex shrink-0' : 'contents'}>
                <ChromeErrorBoundary scope="vertical-tab-bar">
                  <Suspense fallback={null}>
                    <VerticalTabBar />
                  </Suspense>
                </ChromeErrorBoundary>
              </div>
            )}
          </div>
        )}
        <div
          className={`flex-1 min-w-0 h-full flex flex-col overflow-hidden ${
            useVerticalAura && useFramedCanvas ? 'gap-1.5' : ''
          }`}
        >
          {!hideChrome && !zenMode && (
            <>
              {useVerticalAura ? (
                <div ref={toolbarRegionRef} className="contents">
                  <ChromeErrorBoundary scope="aura-caption-bar">
                    <Suspense fallback={null}>
                      <AuraCaptionBar />
                    </Suspense>
                  </ChromeErrorBoundary>
                </div>
              ) : useIslandHeader ? (
                <div ref={toolbarRegionRef} className="contents">
                  <UnifiedIslandBar />
                </div>
              ) : (
                <div ref={toolbarRegionRef} className="contents">
                  <ChromeErrorBoundary scope="titlebar">
                    <Suspense fallback={null}>
                      <Titlebar />
                    </Suspense>
                  </ChromeErrorBoundary>
                  <ChromeErrorBoundary scope="toolbar">
                    <Suspense fallback={null}>
                      <Toolbar />
                    </Suspense>
                  </ChromeErrorBoundary>
                </div>
              )}
              {settings.showBookmarksBar && (
                <div ref={bookmarksRegionRef} className="contents">
                  <ChromeErrorBoundary scope="bookmarks-bar">
                    <Suspense fallback={null}>
                      <BookmarksBar />
                    </Suspense>
                  </ChromeErrorBoundary>
                </div>
              )}
              {isSplitActive && (
                <ChromeErrorBoundary scope="split-view-bar">
                  <Suspense fallback={null}>
                    <SplitViewBar />
                  </Suspense>
                </ChromeErrorBoundary>
              )}
              <ChromeErrorBoundary scope="findbar">
                <Suspense fallback={null}>{findBarOpen && <FindBar />}</Suspense>
              </ChromeErrorBoundary>
            </>
          )}

          <ShellBannersRegion edgeToEdge={edgeToEdge} />

          {/* Main Content Area: Toggleable Glass Drawer / Vertical Rail + Framed Rounded Stage + Companion Sidebar */}
          <div
            className={`flex flex-1 min-h-0 overflow-hidden ${
              useVerticalAura && useFramedCanvas
                ? `${autoHideActive ? 'ps-2 ' : ''}pe-2 pb-2 gap-2`
                : !useVerticalAura && useFramedCanvas
                  ? 'px-2 pb-2 pt-1 gap-2'
                  : ''
            }`}
          >
            {!edgeToEdge && !useVerticalAura && useIslandHeader && glassDrawerOpen && (
              <ChromeErrorBoundary scope="glass-drawer">
                <Suspense fallback={null}>
                  <GlassDrawer />
                </Suspense>
              </ChromeErrorBoundary>
            )}
            {!edgeToEdge && !useVerticalAura && settings.tabLayout === 'vertical' && (
              <div ref={verticalRegionRef} className="contents">
                <ChromeErrorBoundary scope="vertical-tab-bar">
                  <Suspense fallback={null}>
                    <VerticalTabBar />
                  </Suspense>
                </ChromeErrorBoundary>
              </div>
            )}
            <SplitViewStage
              edgeToEdge={edgeToEdge}
              useFramedCanvas={useFramedCanvas}
              isPrivateMode={isPrivateMode}
              isFullScreen={isFullScreen}
              isSplitActive={isSplitActive}
              isActiveWorkspaceLocked={isActiveWorkspaceLocked}
              splitView={splitView}
              splitPaneSlots={splitPaneSlots}
              activeTab={activeTab}
              leftSplitTab={leftSplitTab}
              rightSplitTab={rightSplitTab}
              showInternalPage={showInternalPage}
              readerContent={readerContent}
              viewportRef={viewportRef}
              bindViewportRef={bindViewportRef}
            />
            {!edgeToEdge && <Sidebar />}
          </div>
        </div>
      </div>

      <ShellOverlaysLayer
        overlayRegionRef={overlayRegionRef}
        viewportRef={viewportRef}
        isFullScreen={isFullScreen}
        fullscreenChromeRevealed={fullscreenChromeRevealed}
        setFullscreenChromeRevealed={setFullscreenChromeRevealed}
        useVerticalAura={settings.tabLayout === 'vertical' && effectiveChromeStyle !== 'classic'}
        useIslandHeader={useIslandHeader}
        zenMode={zenMode}
        findBarOpen={findBarOpen}
        activePopover={activePopover}
        qrModalOpen={qrModalOpen}
        regionCaptureOpen={regionCaptureOpen}
        visualSwitcherOpen={visualSwitcherOpen}
        clearDataModalOpen={clearDataModalOpen}
        commandPaletteOpen={commandPaletteOpen}
        tabContextMenu={tabContextMenu}
        showOnboarding={showOnboarding}
        mouseGesturesEnabled={settings.mouseGesturesEnabled}
        hasVisibleWebTab={hasVisibleWebTab}
        hasBlockingOverlay={hasOverlay}
        glanceOpen={Boolean(glance?.open)}
      />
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
