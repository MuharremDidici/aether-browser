import React, { createContext, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { GlanceState, PwaManifestSummary, ReaderModeContent, ScreenshotResult } from '@shared/types';
import type {
  VaultAutofillStatePayload,
  VaultPasswordPromptPayload,
} from '@shared/security-types';
import { flushClipboardAutoClear } from '../../utils/clipboard';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { normalizeLang, translateCached } from '../../i18n/localeCache';
import type { LanguageCode } from '../../i18n/types';
import { useBootstrapCoordinator } from '../bootstrapCoordinator';
import {
  ApiContext,
  AutofillOverlayContext,
  CutoutVersionContext,
  FindBarStateContext,
  FullscreenStateContext,
  GlanceStateContext,
  ModalOverlayStateContext,
  OmniboxOverlayContext,
  OmniboxOverlayDispatchContext,
  OverlayActionsContext,
  OverlayCoreContext,
  OverlayDispatchContext,
  PopoverStateContext,
  SettingsCoreContext,
  SettingsDispatchContext,
  SidebarStateContext,
  TelemetryDispatchContext,
} from '../contexts';
import type {
  ActivePopover,
  AutofillOverlayContextValue,
  CutoutVersionContextValue,
  ExtendedSidebarPanel,
  FindBarStateContextValue,
  FullscreenStateContextValue,
  GlanceStateContextValue,
  ModalOverlayStateContextValue,
  OmniboxOverlayContextValue,
  OmniboxOverlayInternalDispatch,
  OverlayActionsContextValue,
  OverlayCoreContextValue,
  OverlayInternalDispatch,
  PopoverStateContextValue,
  SidebarStateContextValue,
  TabContextMenuState,
} from '../types';

export interface ScreenshotStateContextValue {
  lastScreenshot: ScreenshotResult | null;
  setLastScreenshot: (result: ScreenshotResult | null) => void;
}

const ScreenshotStateContext = createContext<ScreenshotStateContextValue | null>(null);

const EMPTY_PWA_APPS: PwaManifestSummary[] = [];
export const PwaAppsContext = createContext<PwaManifestSummary[]>(EMPTY_PWA_APPS);

export function useInstalledPwas(): PwaManifestSummary[] {
  return useContext(PwaAppsContext);
}

/** Reads isolated screenshot state, falling back to AutofillOverlayContext for legacy unit-test wrappers. */
export function useScreenshotState(): ScreenshotStateContextValue {
  const screenshotCtx = useContext(ScreenshotStateContext);
  const autofillCtx = useContext(AutofillOverlayContext);
  if (screenshotCtx) return screenshotCtx;
  if (autofillCtx) {
    return {
      lastScreenshot: autofillCtx.lastScreenshot,
      setLastScreenshot: autofillCtx.setLastScreenshot,
    };
  }
  throw new Error('useScreenshotState must be used inside BrowserProvider');
}

export const OmniboxOverlayProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [omniboxDropdownOpen, setOmniboxDropdownOpen] = useState(false);
  const [omniboxFocusTrigger, setOmniboxFocusTrigger] = useState(0);
  const omniboxDropdownOpenRef = useRef(omniboxDropdownOpen);
  useLayoutEffect(() => {
    omniboxDropdownOpenRef.current = omniboxDropdownOpen;
  }, [omniboxDropdownOpen]);

  const focusOmnibox = useCallback(() => {
    setOmniboxFocusTrigger((n) => n + 1);
  }, []);

  const dispatch = useMemo<OmniboxOverlayInternalDispatch>(
    () => ({
      setOmniboxDropdownOpen,
      focusOmnibox,
      omniboxDropdownOpenRef,
    }),
    [focusOmnibox]
  );

  const value = useMemo<OmniboxOverlayContextValue>(
    () => ({
      omniboxDropdownOpen,
      setOmniboxDropdownOpen,
      omniboxFocusTrigger,
      focusOmnibox,
    }),
    [omniboxDropdownOpen, omniboxFocusTrigger, focusOmnibox]
  );

  return (
    <OmniboxOverlayDispatchContext.Provider value={dispatch}>
      <OmniboxOverlayContext.Provider value={value}>{children}</OmniboxOverlayContext.Provider>
    </OmniboxOverlayDispatchContext.Provider>
  );
};

export const OverlayProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useContext(ApiContext);
  const api = apiProp ?? ctxApi;
  if (!api) throw new Error('OverlayProvider must be used inside BrowserProvider');
  const bootstrapCoordinator = useBootstrapCoordinator();
  const omniboxDispatch = useContext(OmniboxOverlayDispatchContext);
  const settingsCore = useContext(SettingsCoreContext);
  const settingsDispatch = useContext(SettingsDispatchContext);
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;

  const [sidebarPanel, setSidebarPanel] = useState<ExtendedSidebarPanel>('none');
  const [verticalTabsCollapsed, setVerticalTabsCollapsed] = useState(false);
  const [glassDrawerOpen, setGlassDrawerOpen] = useState(false);
  const [activePopover, setActivePopover] = useState<ActivePopover>('none');
  const [commandPaletteOpen, setCommandPaletteOpen] = useState(false);
  const [findBarOpen, setFindBarOpen] = useState(false);
  const [clearDataModalOpen, setClearDataModalOpen] = useState(false);
  const [zenMode, setZenMode] = useState(false);
  const [visualSwitcherOpen, setVisualSwitcherOpen] = useState(false);
  const [qrModalOpen, setQrModalOpen] = useState(false);
  const [regionCaptureOpen, setRegionCaptureOpen] = useState(false);
  const [lastScreenshot, setLastScreenshot] = useState<ScreenshotResult | null>(null);
  const [readerContent, setReaderContent] = useState<ReaderModeContent | null>(null);
  const [tabContextMenu, setTabContextMenu] = useState<TabContextMenuState | null>(null);
  const [passwordPrompt, setPasswordPrompt] = useState<VaultPasswordPromptPayload | null>(null);
  const [autofillState, setAutofillState] = useState<VaultAutofillStatePayload | null>(null);
  const [installedPwas, setInstalledPwas] = useState<PwaManifestSummary[]>(EMPTY_PWA_APPS);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [glance, setGlance] = useState<GlanceState>({
    open: false,
    url: null,
    title: null,
    sourceTabId: null,
    workspaceId: null,
    loading: false,
  });

  const readerContentRef = useRef<ReaderModeContent | null>(readerContent);
  const findBarOpenRef = useRef<boolean>(findBarOpen);
  const autofillReqSeqRef = useRef(0);
  const glanceReqSeqRef = useRef(0);
  const glanceOpenRef = useRef(glance.open);
  useLayoutEffect(() => {
    readerContentRef.current = readerContent;
    findBarOpenRef.current = findBarOpen;
    glanceOpenRef.current = glance.open;
  }, [readerContent, findBarOpen, glance.open]);
  const pwaAppsSeqRef = useRef(0);
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
  const dismissHandlersRef = useRef<Set<() => void>>(new Set());
  const [cutoutCacheVersion, setCutoutCacheVersion] = useState(0);

  const registerDismissHandler = useCallback((handler: () => void) => {
    dismissHandlersRef.current.add(handler);
    return () => {
      dismissHandlersRef.current.delete(handler);
    };
  }, []);

  const invalidateCutouts = useCallback(() => {
    setCutoutCacheVersion((v) => v + 1);
    if (typeof window !== 'undefined') {
      window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
    }
  }, []);

  const runRegisteredDismissHandlers = useCallback(() => {
    for (const handler of Array.from(dismissHandlersRef.current)) {
      try {
        handler();
      } catch (err) {
        console.error('[OverlayProvider] Dismiss handler failed:', err);
      }
    }
  }, []);

  const toggleSidebarPanel = useCallback((panel: Exclude<ExtendedSidebarPanel, 'none'>) => {
    setSidebarPanel((prev) => (prev === panel ? 'none' : panel));
  }, []);

  const focusOmnibox = useCallback(() => {
    omniboxDispatch?.focusOmnibox();
  }, [omniboxDispatch]);

  const closeAllOverlays = useCallback(
    (activeTabId?: string | null) => {
      setActivePopover('none');
      omniboxDispatch?.setOmniboxDropdownOpen(false);
      setCommandPaletteOpen(false);
      setTabContextMenu(null);
      setReaderContent(null);
      setClearDataModalOpen(false);
      setVisualSwitcherOpen(false);
      setQrModalOpen(false);
      setRegionCaptureOpen(false);
      glanceReqSeqRef.current += 1;
      const wasGlanceOpen = glanceOpenRef.current;
      glanceOpenRef.current = false;
      setGlance((prev) =>
        prev.open ? { open: false, url: null, title: null, sourceTabId: null, loading: false } : prev
      );
      if (wasGlanceOpen) {
        void api.glance?.close().catch((err) => {
          logIgnoredError('OverlayProvider.closeAllGlance', err);
        });
      }
      if (findBarOpenRef.current && activeTabId) {
        api.tabs.stopFind(activeTabId).catch((err) => {
          logIgnoredError('OverlayProvider.stopFind', err);
        });
      }
      findBarOpenRef.current = false;
      setFindBarOpen(false);
      runRegisteredDismissHandlers();
    },
    [api, omniboxDispatch, runRegisteredDismissHandlers]
  );

  const openGlance = useCallback(
    async (url: string, sourceTabId?: string | null) => {
      const seq = ++glanceReqSeqRef.current;
      glanceOpenRef.current = true;
      setGlance({
        open: true,
        url,
        title: url,
        sourceTabId: sourceTabId ?? null,
        loading: true,
      });
      try {
        if (api.glance?.open) {
          const next = await api.glance.open(url, sourceTabId);
          if (mountedRef.current && glanceReqSeqRef.current === seq) {
            glanceOpenRef.current = Boolean(next.open);
            setGlance(next);
          }
        }
      } catch (err) {
        console.warn('[OverlayProvider] Failed to open glance:', err);
        if (mountedRef.current && glanceReqSeqRef.current === seq) {
          setGlance((prev) => (prev.loading ? { ...prev, loading: false } : prev));
        }
      }
    },
    [api]
  );

  const closeGlance = useCallback(async () => {
    glanceReqSeqRef.current += 1;
    glanceOpenRef.current = false;
    setGlance({ open: false, url: null, title: null, sourceTabId: null, loading: false });
    try {
      await api.glance?.close();
    } catch (err) {
      logIgnoredError('OverlayProvider.closeGlance', err);
    }
  }, [api]);

  const promoteGlanceToTab = useCallback(async () => {
    const seq = ++glanceReqSeqRef.current;
    try {
      await api.glance?.promoteToTab();
      if (mountedRef.current && glanceReqSeqRef.current === seq) {
        glanceOpenRef.current = false;
        setGlance({ open: false, url: null, title: null, sourceTabId: null, loading: false });
      }
    } catch (err) {
      logIgnoredError('OverlayProvider.promoteGlanceToTab', err);
      telemetryDispatch?.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
    }
  }, [api, telemetryDispatch, langRef]);

  const promoteGlanceToSplit = useCallback(async () => {
    const seq = ++glanceReqSeqRef.current;
    try {
      await api.glance?.promoteToSplit();
      if (mountedRef.current && glanceReqSeqRef.current === seq) {
        glanceOpenRef.current = false;
        setGlance({ open: false, url: null, title: null, sourceTabId: null, loading: false });
      }
    } catch (err) {
      logIgnoredError('OverlayProvider.promoteGlanceToSplit', err);
      telemetryDispatch?.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
    }
  }, [api, telemetryDispatch, langRef]);

  const dismissFloatingOverlays = useCallback(() => {
    setActivePopover('none');
    omniboxDispatch?.setOmniboxDropdownOpen(false);
    setCommandPaletteOpen(false);
    setTabContextMenu(null);
    setClearDataModalOpen(false);
    setVisualSwitcherOpen(false);
    setQrModalOpen(false);
    findBarOpenRef.current = false;
    setFindBarOpen(false);
    runRegisteredDismissHandlers();
  }, [omniboxDispatch, runRegisteredDismissHandlers]);

  useEffect(() => {
    const unsubs = [
      api.on.dismissOverlays((payload) => {
        if (payload && payload.keepPersistent === false) {
          closeAllOverlays();
        } else {
          dismissFloatingOverlays();
        }
      }),
      api.on.vaultPasswordPrompt((payload) => {
        setPasswordPrompt(payload);
        if (payload) {
          setActivePopover('password');
        } else {
          setActivePopover((prev) => (prev === 'password' ? 'none' : prev));
        }
      }),
      api.on.vaultAutofillState((payload) => {
        autofillReqSeqRef.current += 1;
        setAutofillState(payload);
        if (payload?.showPicker && !payload.locked && payload.entries.length > 0) {
          setActivePopover('password');
        }
      }),
      api.on.vaultStatus((status) => {
        if (status && !status.unlocked) {
          void flushClipboardAutoClear();
        }
      }),
      ...(api.on.glanceUpdated
        ? [
            api.on.glanceUpdated((next) => {
              glanceReqSeqRef.current += 1;
              glanceOpenRef.current = Boolean(next.open);
              setGlance(next);
            }),
          ]
        : []),
      ...(api.on.pwaAppsUpdated
        ? [
            api.on.pwaAppsUpdated((apps) => {
              pwaAppsSeqRef.current += 1;
              if (Array.isArray(apps)) {
                setInstalledPwas(apps);
              }
            }),
          ]
        : []),
      ...(api.on.fullscreenChanged
        ? [
            api.on.fullscreenChanged((payload) => {
              if (typeof payload?.fullscreen === 'boolean') {
                setIsFullscreen(payload.fullscreen);
              }
            }),
          ]
        : []),
    ];
    return () => unsubs.forEach((u) => u());
  }, [api, closeAllOverlays, dismissFloatingOverlays]);

  useEffect(() => {
    let active = true;
    const startSeq = pwaAppsSeqRef.current;

    const loadFallback = () => {
      if (typeof api.pwa?.list !== 'function') return;
      api.pwa
        .list()
        .then((apps) => {
          if (
            active &&
            mountedRef.current &&
            pwaAppsSeqRef.current === startSeq &&
            Array.isArray(apps)
          ) {
            setInstalledPwas(apps);
          }
        })
        .catch((err) => {
          logIgnoredError('OverlayProvider.loadPwas', err);
        });
    };

    if (bootstrapCoordinator && !apiProp) {
      void bootstrapCoordinator.waitForSnapshot().then((snapshot) => {
        if (!active || !mountedRef.current || pwaAppsSeqRef.current !== startSeq) return;
        const bootPwas = snapshot?.bootstrap?.installedPwas;
        if (Array.isArray(bootPwas)) {
          setInstalledPwas(bootPwas);
          return;
        }
        loadFallback();
      });
    } else {
      loadFallback();
    }

    return () => {
      active = false;
    };
  }, [api, apiProp, bootstrapCoordinator]);

  // Full-viewport blocking modals & overlays hide child WebView2 so dimmed scrims render
  // cleanly and clicking outside dismisses the modal without clicking through into live pages.
  // Non-blocking floating popovers/dropdowns/menus and VisualTabSwitcher stay live at 60 FPS via `setOverlayCutouts`.
  const onboardingOpen = Boolean(
    settingsCore?.hydrated && settingsCore.settings.onboardingCompleted === false
  );
  const hasOverlay =
    readerContent !== null ||
    regionCaptureOpen ||
    commandPaletteOpen ||
    clearDataModalOpen ||
    qrModalOpen ||
    onboardingOpen;
  const prevHasOverlayRef = useRef(false);

  useEffect(() => {
    if (visualSwitcherOpen) {
      omniboxDispatch?.setOmniboxDropdownOpen(false);
    }
  }, [visualSwitcherOpen, omniboxDispatch]);

  useEffect(() => {
    if (prevHasOverlayRef.current === hasOverlay) return;
    prevHasOverlayRef.current = hasOverlay;
    api.window.setOverlayVisible(hasOverlay).catch((err) => {
      logIgnoredError('OverlayProvider.setOverlayVisible', err);
    });
  }, [api, hasOverlay]);

  const dispatch = useMemo<OverlayInternalDispatch>(
    () => ({
      setActivePopover,
      setCommandPaletteOpen,
      setReaderContent,
      setAutofillState,
      readerContentRef,
      autofillReqSeqRef,
    }),
    []
  );

  const overlayActionsValue = useMemo<OverlayActionsContextValue>(
    () => ({
      setSidebarPanel,
      toggleSidebarPanel,
      setVerticalTabsCollapsed,
      setGlassDrawerOpen,
      setActivePopover,
      focusOmnibox,
      setCommandPaletteOpen,
      setFindBarOpen,
      setClearDataModalOpen,
      setZenMode,
      setVisualSwitcherOpen,
      setQrModalOpen,
      setRegionCaptureOpen,
      setReaderContent,
      setTabContextMenu,
      closeAllOverlays,
      registerDismissHandler,
      invalidateCutouts,
      openGlance,
      closeGlance,
      promoteGlanceToTab,
      promoteGlanceToSplit,
    }),
    [
      toggleSidebarPanel,
      focusOmnibox,
      closeAllOverlays,
      registerDismissHandler,
      invalidateCutouts,
      openGlance,
      closeGlance,
      promoteGlanceToTab,
      promoteGlanceToSplit,
    ]
  );

  const popoverStateValue = useMemo<PopoverStateContextValue>(
    () => ({ activePopover, setActivePopover }),
    [activePopover]
  );
  const findBarStateValue = useMemo<FindBarStateContextValue>(
    () => ({ findBarOpen, setFindBarOpen }),
    [findBarOpen]
  );
  const sidebarStateValue = useMemo<SidebarStateContextValue>(
    () => ({
      sidebarPanel,
      setSidebarPanel,
      toggleSidebarPanel,
      verticalTabsCollapsed,
      setVerticalTabsCollapsed,
      glassDrawerOpen,
      setGlassDrawerOpen,
    }),
    [sidebarPanel, toggleSidebarPanel, verticalTabsCollapsed, glassDrawerOpen]
  );
  const glanceStateValue = useMemo<GlanceStateContextValue>(
    () => ({
      glance,
      openGlance,
      closeGlance,
      promoteGlanceToTab,
      promoteGlanceToSplit,
    }),
    [glance, openGlance, closeGlance, promoteGlanceToTab, promoteGlanceToSplit]
  );
  const modalOverlayStateValue = useMemo<ModalOverlayStateContextValue>(
    () => ({
      commandPaletteOpen,
      clearDataModalOpen,
      zenMode,
      visualSwitcherOpen,
      qrModalOpen,
      regionCaptureOpen,
      readerContent,
      tabContextMenu,
      hasOverlay,
    }),
    [
      commandPaletteOpen,
      clearDataModalOpen,
      zenMode,
      visualSwitcherOpen,
      qrModalOpen,
      regionCaptureOpen,
      readerContent,
      tabContextMenu,
      hasOverlay,
    ]
  );
  const fullscreenStateValue = useMemo<FullscreenStateContextValue>(
    () => ({ isFullscreen }),
    [isFullscreen]
  );

  const coreValue = useMemo<OverlayCoreContextValue>(
    () => ({
      ...sidebarStateValue,
      ...popoverStateValue,
      ...findBarStateValue,
      ...modalOverlayStateValue,
      ...glanceStateValue,
      ...overlayActionsValue,
      isFullscreen,
    }),
    [
      sidebarStateValue,
      popoverStateValue,
      findBarStateValue,
      modalOverlayStateValue,
      glanceStateValue,
      overlayActionsValue,
      isFullscreen,
    ]
  );

  const cutoutValue = useMemo<CutoutVersionContextValue>(
    () => ({ cutoutCacheVersion, invalidateCutouts }),
    [cutoutCacheVersion, invalidateCutouts]
  );

  const screenshotValue = useMemo<ScreenshotStateContextValue>(
    () => ({
      lastScreenshot,
      setLastScreenshot,
    }),
    [lastScreenshot]
  );

  // Keep screenshot state isolated so captures never re-render AutofillToastWatcher or password consumers.
  // `lastScreenshot: null` is retained solely for legacy test wrappers typing against AutofillOverlayContextValue.
  const autofillValue = useMemo<AutofillOverlayContextValue>(
    () => ({
      autofillState,
      setAutofillState,
      passwordPrompt,
      setPasswordPrompt,
      lastScreenshot: null,
      setLastScreenshot,
    }),
    [autofillState, passwordPrompt]
  );

  return (
    <OverlayDispatchContext.Provider value={dispatch}>
      <OverlayActionsContext.Provider value={overlayActionsValue}>
        <PopoverStateContext.Provider value={popoverStateValue}>
          <FindBarStateContext.Provider value={findBarStateValue}>
            <SidebarStateContext.Provider value={sidebarStateValue}>
              <GlanceStateContext.Provider value={glanceStateValue}>
                <ModalOverlayStateContext.Provider value={modalOverlayStateValue}>
                  <FullscreenStateContext.Provider value={fullscreenStateValue}>
                    <CutoutVersionContext.Provider value={cutoutValue}>
                      <ScreenshotStateContext.Provider value={screenshotValue}>
                        <AutofillOverlayContext.Provider value={autofillValue}>
                          <PwaAppsContext.Provider value={installedPwas}>
                            <OverlayCoreContext.Provider value={coreValue}>
                              {children}
                            </OverlayCoreContext.Provider>
                          </PwaAppsContext.Provider>
                        </AutofillOverlayContext.Provider>
                      </ScreenshotStateContext.Provider>
                    </CutoutVersionContext.Provider>
                  </FullscreenStateContext.Provider>
                </ModalOverlayStateContext.Provider>
              </GlanceStateContext.Provider>
            </SidebarStateContext.Provider>
          </FindBarStateContext.Provider>
        </PopoverStateContext.Provider>
      </OverlayActionsContext.Provider>
    </OverlayDispatchContext.Provider>
  );
};
