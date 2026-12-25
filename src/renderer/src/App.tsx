import React, { Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { ChromeLayoutInsets, SplitPaneSlot } from '@shared/types';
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
  preloadHotMenus,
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
  const maxButtonElRef = useRef<HTMLElement | null>(null);
  const sidebarStageElRef = useRef<HTMLElement | null>(null);
  const [viewportLeft, setViewportLeft] = useState(0);
  const viewportLeftRef = useRef(0);
  const lastInsetsSigRef = useRef<string>('');
  const [fullscreenChromeRevealed, setFullscreenChromeRevealed] = useState(false);

  const dismissFullscreenChrome = useCallback(() => {
    setFullscreenChromeRevealed(false);
  }, []);

  const isFullScreen = windowState.isFullScreen;
  const isFullScreenRef = useRef(isFullScreen);
  isFullScreenRef.current = isFullScreen;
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
  const useFramedCanvasRef = useRef(useFramedCanvas);
  useFramedCanvasRef.current = useFramedCanvas;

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

  // Sync exact native WebView2 insets whenever chrome geometry changes
  const syncInsets = useCallback(() => {
    if (isFullScreenRef.current) {
      document.documentElement?.style?.setProperty?.('--aether-chrome-top', '0px');
      document.documentElement?.style?.setProperty?.('--aether-left-offset', '0px');
      if (viewportLeftRef.current !== 0) {
        viewportLeftRef.current = 0;
        setViewportLeft(0);
      }
      const fsSig = '0,0,0,0,0,none,none';
      if (lastInsetsSigRef.current === fsSig) return;
      lastInsetsSigRef.current = fsSig;
      const fsPayload: ChromeLayoutInsets = {
        top: 0,
        left: 0,
        right: 0,
        bottom: 0,
        cornerRadius: 0,
        maxButtonRect: null,
        sidebarStageRect: null,
      };
      api.window.setInsets(fsPayload).catch((err) => logIgnoredError('App.setInsetsFullscreen', err));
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
    let cachedMaxBtn = maxButtonElRef.current;
    if (!cachedMaxBtn || !cachedMaxBtn.isConnected) {
      cachedMaxBtn = document.querySelector<HTMLElement>('[data-aether-max-button="true"]');
      maxButtonElRef.current = cachedMaxBtn;
    }
    if (cachedMaxBtn) {
      const r = cachedMaxBtn.getBoundingClientRect();
      if (r.width > 0 && r.height > 0) {
        maxButtonRect = {
          x: Math.round(r.left),
          y: Math.round(r.top),
          width: Math.round(r.width),
          height: Math.round(r.height),
        };
      }
    }
    let sidebarStageRect: { x: number; y: number; width: number; height: number } | null = null;
    let sidebarStageEl = sidebarStageElRef.current;
    if (!sidebarStageEl || !sidebarStageEl.isConnected) {
      sidebarStageEl = document.querySelector<HTMLElement>(
        '[data-aether-sidebar-app-stage="true"]'
      );
      sidebarStageElRef.current = sidebarStageEl;
    }
    if (sidebarStageEl) {
      const sr = sidebarStageEl.getBoundingClientRect();
      if (sr.width > 0 && sr.height > 0) {
        sidebarStageRect = {
          x: Math.round(sr.left),
          y: Math.round(sr.top),
          width: Math.round(sr.width),
          height: Math.round(sr.height),
        };
      }
    }
    const sig = `${top},${left},${right},${bottom},${cornerRadius},${
      maxButtonRect
        ? `${maxButtonRect.x},${maxButtonRect.y},${maxButtonRect.width},${maxButtonRect.height}`
        : 'none'
    },${
      sidebarStageRect
        ? `${sidebarStageRect.x},${sidebarStageRect.y},${sidebarStageRect.width},${sidebarStageRect.height}`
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
      sidebarStageRect,
    };
    api.window.setInsets(payload).catch((err) => logIgnoredError('App.setInsets', err));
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
  ]);

  const chromeReadySentRef = useRef(false);
  useEffect(() => {
    if (chromeReadySentRef.current) return;
    chromeReadySentRef.current = true;
    api.window.chromeReady?.().catch((err) => logIgnoredError('App.chromeReady', err));
  }, [api]);

  useEffect(() => {
    if (typeof window === 'undefined' || settings.eco?.mode === 'ultra-eco') return;
    const win = window as Window & {
      requestIdleCallback?: (cb: () => void, opts?: { timeout?: number }) => number;
      cancelIdleCallback?: (id: number) => void;
    };
    if (typeof win.requestIdleCallback === 'function') {
      const idleId = win.requestIdleCallback(() => preloadHotMenus(), { timeout: 1500 });
      return () => {
        win.cancelIdleCallback?.(idleId);
      };
    }
    const timerId = window.setTimeout(preloadHotMenus, 450);
    return () => {
      window.clearTimeout(timerId);
    };
  }, [settings.eco?.mode]);

  // Close previously open floating overlays when entering fullscreen for a clean canvas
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

  useLayoutEffect(() => {
    if (typeof document === 'undefined' || !document.documentElement) return;
    const root = document.documentElement;
    root.classList.toggle('aether-mica', Boolean(settings.micaBackdrop));
    return () => {
      root.classList.remove('aether-mica');
    };
  }, [settings.micaBackdrop]);

  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);

  // Sync private-mode markers; theme polarity (`dark` class) is owned by SettingsProvider -> applyThemeToDocument.
  useLayoutEffect(() => {
    if (typeof document === 'undefined' || !document.documentElement) return;
    const root = document.documentElement;
    root.classList.toggle('aether-private-mode', isPrivateMode);
    if (isPrivateMode) {
      root.setAttribute('data-private-mode', 'true');
    } else {
      root.removeAttribute('data-private-mode');
    }
    return () => {
      root.classList.remove('aether-private-mode');
      root.removeAttribute('data-private-mode');
    };
  }, [isPrivateMode]);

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
    window.dispatchEvent(new Event('aether:sync-insets'));
    window.dispatchEvent(new CustomEvent('aether:sync-cutouts-now'));
  }, [autoHideActive, autoHideRevealed, isActiveWorkspaceLocked, isSplitShowing, splitView.layout]);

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
