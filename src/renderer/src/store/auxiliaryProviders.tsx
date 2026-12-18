import React, { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type {
  AppUpdateState,
  BrowserProfile,
  ExtensionInstallResult,
  GlanceState,
  InstalledExtension,
  ProfileSwitchResult,
  ProfilesManifest,
  ReaderModeContent,
  ScreenshotResult,
  SidebarAppState,
} from '@shared/types';
import type {
  ForgetfulDomainToggleResult,
  InlineAutofillKind,
  InlineAutofillRequest,
  InlineAutofillResult,
  PermissionDecision,
  PermissionPromptPayload,
  TunnelConfig,
  TunnelMode,
  TunnelStatus,
  TunnelTestResult,
  VaultAddress,
  VaultAddressInput,
  VaultAutofillStatePayload,
  VaultCard,
  VaultCardInput,
  VaultCardSummary,
  VaultPasswordPromptPayload,
} from '@shared/security-types';
import { normalizeLang, translateCached } from '../i18n/localeCache';
import type { LanguageCode } from '../i18n/types';
import { flushClipboardAutoClear } from '../utils/clipboard';
import {
  ApiContext,
  AppUpdateContext,
  AutofillOverlayContext,
  CutoutVersionContext,
  DEFAULT_APP_UPDATE_STATE,
  DEFAULT_PROFILES_MANIFEST,
  DEFAULT_SIDEBAR_APP_STATE,
  DEFAULT_TUNNEL_CONFIG,
  DEFAULT_TUNNEL_STATUS,
  ExtensionsContext,
  OmniboxOverlayContext,
  OmniboxOverlayDispatchContext,
  OverlayCoreContext,
  OverlayDispatchContext,
  PermissionPromptContext,
  ProfilesContext,
  SettingsContext,
  SettingsCoreContext,
  SettingsDispatchContext,
  SidebarAppContext,
  TelemetryDispatchContext,
  TunnelContext,
  VaultAutofillContext,
  useApi,
} from './contexts';
import type {
  ActivePopover,
  AppUpdateContextValue,
  AutofillOverlayContextValue,
  CutoutVersionContextValue,
  ExtendedSidebarPanel,
  ExtensionsContextValue,
  OmniboxOverlayContextValue,
  OmniboxOverlayInternalDispatch,
  OverlayCoreContextValue,
  OverlayInternalDispatch,
  PermissionPromptContextValue,
  ProfilesContextValue,
  SidebarAppContextValue,
  TabContextMenuState,
  TunnelContextValue,
  VaultAutofillContextValue,
} from './types';

export const OmniboxOverlayProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [omniboxDropdownOpen, setOmniboxDropdownOpen] = useState(false);
  const [omniboxFocusTrigger, setOmniboxFocusTrigger] = useState(0);
  const omniboxDropdownOpenRef = useRef(omniboxDropdownOpen);
  omniboxDropdownOpenRef.current = omniboxDropdownOpen;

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
  const omniboxDispatch = useContext(OmniboxOverlayDispatchContext);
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
  const [glance, setGlance] = useState<GlanceState>({
    open: false,
    url: null,
    title: null,
    sourceTabId: null,
    workspaceId: null,
    loading: false,
  });

  const readerContentRef = useRef<ReaderModeContent | null>(readerContent);
  readerContentRef.current = readerContent;
  const findBarOpenRef = useRef<boolean>(findBarOpen);
  findBarOpenRef.current = findBarOpen;
  const autofillReqSeqRef = useRef(0);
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
      setGlance((prev) =>
        prev.open ? { open: false, url: null, title: null, sourceTabId: null } : prev
      );
      if (findBarOpenRef.current && activeTabId) {
        api.tabs.stopFind(activeTabId).catch(() => {});
      }
      findBarOpenRef.current = false;
      setFindBarOpen(false);
      runRegisteredDismissHandlers();
    },
    [api, omniboxDispatch, runRegisteredDismissHandlers]
  );

  const openGlance = useCallback(
    async (url: string, sourceTabId?: string | null) => {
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
          setGlance(next);
        }
      } catch (err) {
        console.warn('[OverlayProvider] Failed to open glance:', err);
      }
    },
    [api]
  );

  const closeGlance = useCallback(async () => {
    setGlance({ open: false, url: null, title: null, sourceTabId: null, loading: false });
    try {
      await api.glance?.close();
    } catch {
      // ignore
    }
  }, [api]);

  const promoteGlanceToTab = useCallback(async () => {
    try {
      await api.glance?.promoteToTab();
    } finally {
      setGlance({ open: false, url: null, title: null, sourceTabId: null, loading: false });
    }
  }, [api]);

  const promoteGlanceToSplit = useCallback(async () => {
    try {
      await api.glance?.promoteToSplit();
    } finally {
      setGlance({ open: false, url: null, title: null, sourceTabId: null, loading: false });
    }
  }, [api]);

  const dismissFloatingOverlays = useCallback(() => {
    setActivePopover('none');
    omniboxDispatch?.setOmniboxDropdownOpen(false);
    setCommandPaletteOpen(false);
    setTabContextMenu(null);
    setClearDataModalOpen(false);
    setVisualSwitcherOpen(false);
    setQrModalOpen(false);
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
              setGlance(next);
            }),
          ]
        : []),
    ];
    return () => unsubs.forEach((u) => u());
  }, [api, dismissFloatingOverlays]);

  // Full-viewport overlays (Reader Mode, Region Capture) hide child WebView2; floating popovers/dropdowns/menus
  // render live at 60 FPS over playing video via Win32 SetWindowRgn cutouts (`setOverlayCutouts`).
  const hasOverlay = readerContent !== null || regionCaptureOpen;
  const prevHasOverlayRef = useRef(false);

  useEffect(() => {
    if (prevHasOverlayRef.current === hasOverlay) return;
    prevHasOverlayRef.current = hasOverlay;
    api.window.setOverlayVisible(hasOverlay).catch(() => {});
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

  const coreValue = useMemo<OverlayCoreContextValue>(
    () => ({
      sidebarPanel,
      setSidebarPanel,
      toggleSidebarPanel,
      verticalTabsCollapsed,
      setVerticalTabsCollapsed,
      glassDrawerOpen,
      setGlassDrawerOpen,
      activePopover,
      setActivePopover,
      focusOmnibox,
      commandPaletteOpen,
      setCommandPaletteOpen,
      findBarOpen,
      setFindBarOpen,
      clearDataModalOpen,
      setClearDataModalOpen,
      zenMode,
      setZenMode,
      visualSwitcherOpen,
      setVisualSwitcherOpen,
      qrModalOpen,
      setQrModalOpen,
      regionCaptureOpen,
      setRegionCaptureOpen,
      readerContent,
      setReaderContent,
      tabContextMenu,
      setTabContextMenu,
      hasOverlay,
      closeAllOverlays,
      registerDismissHandler,
      invalidateCutouts,
      glance,
      openGlance,
      closeGlance,
      promoteGlanceToTab,
      promoteGlanceToSplit,
    }),
    [
      sidebarPanel,
      toggleSidebarPanel,
      verticalTabsCollapsed,
      glassDrawerOpen,
      activePopover,
      focusOmnibox,
      commandPaletteOpen,
      findBarOpen,
      clearDataModalOpen,
      zenMode,
      visualSwitcherOpen,
      qrModalOpen,
      regionCaptureOpen,
      readerContent,
      tabContextMenu,
      hasOverlay,
      closeAllOverlays,
      registerDismissHandler,
      invalidateCutouts,
      glance,
      openGlance,
      closeGlance,
      promoteGlanceToTab,
      promoteGlanceToSplit,
    ]
  );

  const cutoutValue = useMemo<CutoutVersionContextValue>(
    () => ({ cutoutCacheVersion, invalidateCutouts }),
    [cutoutCacheVersion, invalidateCutouts]
  );

  const autofillValue = useMemo<AutofillOverlayContextValue>(
    () => ({
      autofillState,
      setAutofillState,
      passwordPrompt,
      setPasswordPrompt,
      lastScreenshot,
      setLastScreenshot,
    }),
    [autofillState, passwordPrompt, lastScreenshot]
  );

  return (
    <OverlayDispatchContext.Provider value={dispatch}>
      <CutoutVersionContext.Provider value={cutoutValue}>
        <AutofillOverlayContext.Provider value={autofillValue}>
          <OverlayCoreContext.Provider value={coreValue}>{children}</OverlayCoreContext.Provider>
        </AutofillOverlayContext.Provider>
      </CutoutVersionContext.Provider>
    </OverlayDispatchContext.Provider>
  );
};

export const PermissionPromptProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const settingsDispatch = useContext(SettingsDispatchContext);
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;
  const [queue, setQueue] = useState<PermissionPromptPayload[]>([]);
  const queueRef = useRef<PermissionPromptPayload[]>(queue);
  queueRef.current = queue;

  useEffect(() => {
    return api.on.permissionPrompt((payload) => {
      if (!payload?.requestId) return;
      setQueue((prev) => {
        if (prev.some((p) => p.requestId === payload.requestId)) return prev;
        return [...prev, payload];
      });
    });
  }, [api]);

  const respondPermissionPrompt = useCallback(
    async (decision: PermissionDecision, remember = false) => {
      const prompt = queueRef.current[0];
      if (!prompt) return;
      queueRef.current = queueRef.current.slice(1);
      setQueue((prev) => prev.filter((p) => p.requestId !== prompt.requestId));
      try {
        await api.security.respondPermissionPrompt({
          requestId: prompt.requestId,
          origin: prompt.origin,
          permission: prompt.permission,
          decision,
          remember,
        });
      } catch (err) {
        console.warn('[useBrowserStore] Failed to respond to permission prompt:', err);
        queueRef.current = [
          prompt,
          ...queueRef.current.filter((p) => p.requestId !== prompt.requestId),
        ];
        setQueue((prev) => [prompt, ...prev.filter((p) => p.requestId !== prompt.requestId)]);
        telemetryDispatch?.showToast(
          translateCached(langRef.current, 'common.actionFailed'),
          'error'
        );
      }
    },
    [api, telemetryDispatch]
  );

  const dismissPermissionPrompt = useCallback(() => {
    const prompt = queueRef.current[0];
    if (!prompt) return;
    queueRef.current = queueRef.current.slice(1);
    setQueue((prev) => prev.filter((p) => p.requestId !== prompt.requestId));
    api.security
      .respondPermissionPrompt({
        requestId: prompt.requestId,
        origin: prompt.origin,
        permission: prompt.permission,
        decision: 'deny',
        remember: false,
      })
      .catch((err) => {
        console.warn('[useBrowserStore] Failed to dismiss permission prompt:', err);
      });
  }, [api]);

  const toggleForgetfulDomain = useCallback(
    async (domain: string): Promise<ForgetfulDomainToggleResult> => {
      const res = await api.security.toggleForgetfulDomain(domain);
      if (settingsDispatch) {
        settingsDispatch.setSettings((prev) => ({
          ...prev,
          shield: {
            ...prev.shield,
            forgetfulDomains: res.forgetfulDomains,
          },
        }));
      }
      return res;
    },
    [api, settingsDispatch]
  );

  const currentPrompt = queue[0] ?? null;
  const pendingCount = queue.length;

  const value = useMemo<PermissionPromptContextValue>(
    () => ({
      currentPrompt,
      pendingCount,
      respondPermissionPrompt,
      dismissPermissionPrompt,
      toggleForgetfulDomain,
    }),
    [
      currentPrompt,
      pendingCount,
      respondPermissionPrompt,
      dismissPermissionPrompt,
      toggleForgetfulDomain,
    ]
  );

  return (
    <PermissionPromptContext.Provider value={value}>
      {children}
    </PermissionPromptContext.Provider>
  );
};

export const AppUpdateProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const settingsDispatch = useContext(SettingsDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;
  const [updateState, setUpdateState] = useState<AppUpdateState>(DEFAULT_APP_UPDATE_STATE);
  const [bannerDismissed, setBannerDismissed] = useState(false);
  const updateEpochRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    let active = true;
    const startEpoch = updateEpochRef.current;
    const unsub = api.on.appUpdateState((next) => {
      updateEpochRef.current += 1;
      setUpdateState(next);
      if (next.status === 'available' || next.status === 'ready') {
        setBannerDismissed(false);
      }
    });

    api.updater
      .getState()
      .then((state) => {
        if (active && state && updateEpochRef.current === startEpoch) {
          setUpdateState(state);
        }
      })
      .catch((err) => {
        console.warn('[useBrowserStore] Failed to load updater state:', err);
      });

    return () => {
      active = false;
      unsub();
    };
  }, [api]);

  const dismissBanner = useCallback(() => setBannerDismissed(true), []);

  const checkForUpdates = useCallback(async () => {
    setBannerDismissed(false);
    const startEpoch = updateEpochRef.current;
    try {
      const next = await api.updater.check();
      if (mountedRef.current && updateEpochRef.current === startEpoch) {
        updateEpochRef.current += 1;
        setUpdateState(next);
      }
      return next;
    } catch (err) {
      console.warn('[useBrowserStore] Failed to check for updates:', err);
      telemetryDispatch?.showToast(
        translateCached(langRef.current, 'common.actionFailed'),
        'error'
      );
      return null;
    }
  }, [api, telemetryDispatch]);

  const downloadUpdate = useCallback(async () => {
    setBannerDismissed(false);
    const startEpoch = updateEpochRef.current;
    try {
      const next = await api.updater.download();
      if (mountedRef.current && updateEpochRef.current === startEpoch) {
        updateEpochRef.current += 1;
        setUpdateState(next);
      }
      return next;
    } catch (err) {
      console.warn('[useBrowserStore] Failed to download update:', err);
      telemetryDispatch?.showToast(
        translateCached(langRef.current, 'common.actionFailed'),
        'error'
      );
      return null;
    }
  }, [api, telemetryDispatch]);

  const installAndRestart = useCallback(async () => {
    try {
      const res = await api.updater.installAndRestart();
      return Boolean(res?.ok);
    } catch (err) {
      console.warn('[useBrowserStore] Failed to install update and restart:', err);
      const msg =
        err instanceof Error && err.message.trim()
          ? err.message
          : translateCached(langRef.current, 'common.actionFailed');
      telemetryDispatch?.showToast(msg, 'error');
      return false;
    }
  }, [api, telemetryDispatch]);

  const value = useMemo<AppUpdateContextValue>(
    () => ({
      updateState,
      bannerDismissed,
      dismissBanner,
      checkForUpdates,
      downloadUpdate,
      installAndRestart,
    }),
    [
      updateState,
      bannerDismissed,
      dismissBanner,
      checkForUpdates,
      downloadUpdate,
      installAndRestart,
    ]
  );

  return <AppUpdateContext.Provider value={value}>{children}</AppUpdateContext.Provider>;
};

export const TunnelProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const settingsCoreCtx = useContext(SettingsCoreContext);
  const legacySettingsCtx = useContext(SettingsContext);
  const settingsDispatch = useContext(SettingsDispatchContext);
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;

  const [tunnelStatus, setTunnelStatus] = useState<TunnelStatus>(DEFAULT_TUNNEL_STATUS);
  const [tunnelTesting, setTunnelTesting] = useState(false);
  const [lastTestResult, setLastTestResult] = useState<TunnelTestResult | null>(null);
  const lastNonOffModeRef = useRef<Exclude<TunnelMode, 'off'>>('fast-dpi');
  const tunnelModeRef = useRef<TunnelMode>(tunnelStatus.mode);
  tunnelModeRef.current = tunnelStatus.mode;
  const prevStateRef = useRef<TunnelStatus['state']>('off');
  const statusEpochRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const settingsTunnelCfg = (settingsCoreCtx ?? legacySettingsCtx)?.settings.tunnel;
  const tunnelCfgMode = settingsTunnelCfg?.mode;
  const tunnelCfgAutoConnect = settingsTunnelCfg?.autoConnectOnStart;
  const tunnelCfgDpiSplit = settingsTunnelCfg?.dpiSplitSni;
  const tunnelCfgDpiChunk = settingsTunnelCfg?.dpiChunkSize;
  const tunnelCfgBlockLan = settingsTunnelCfg?.blockLanInTor;
  const tunnelCfgTorExit = settingsTunnelCfg?.torExitCountry;
  const tunnelCfgProxyUrl = settingsTunnelCfg?.customProxyUrl;
  const tunnelCfgTorBridges = settingsTunnelCfg?.torBridges;
  const tunnelCfgTorEphemeralPrivate = settingsTunnelCfg?.torEphemeralPrivate;
  const hasSettingsTunnelCfg = Boolean(settingsTunnelCfg);
  const fallbackTunnelMode = hasSettingsTunnelCfg ? undefined : tunnelStatus.mode;
  const tunnelConfig = useMemo<TunnelConfig>(() => {
    if (!hasSettingsTunnelCfg) {
      return {
        ...DEFAULT_TUNNEL_CONFIG,
        mode: fallbackTunnelMode ?? 'off',
      };
    }
    return {
      mode: tunnelCfgMode ?? DEFAULT_TUNNEL_CONFIG.mode,
      autoConnectOnStart: tunnelCfgAutoConnect ?? DEFAULT_TUNNEL_CONFIG.autoConnectOnStart,
      dpiSplitSni: tunnelCfgDpiSplit ?? DEFAULT_TUNNEL_CONFIG.dpiSplitSni,
      dpiChunkSize: tunnelCfgDpiChunk ?? DEFAULT_TUNNEL_CONFIG.dpiChunkSize,
      blockLanInTor: tunnelCfgBlockLan ?? DEFAULT_TUNNEL_CONFIG.blockLanInTor,
      torExitCountry: tunnelCfgTorExit ?? DEFAULT_TUNNEL_CONFIG.torExitCountry,
      customProxyUrl: tunnelCfgProxyUrl ?? DEFAULT_TUNNEL_CONFIG.customProxyUrl,
      torBridges: tunnelCfgTorBridges ?? DEFAULT_TUNNEL_CONFIG.torBridges,
      torEphemeralPrivate:
        tunnelCfgTorEphemeralPrivate ?? DEFAULT_TUNNEL_CONFIG.torEphemeralPrivate,
    };
  }, [
    hasSettingsTunnelCfg,
    fallbackTunnelMode,
    tunnelCfgMode,
    tunnelCfgAutoConnect,
    tunnelCfgDpiSplit,
    tunnelCfgDpiChunk,
    tunnelCfgBlockLan,
    tunnelCfgTorExit,
    tunnelCfgProxyUrl,
    tunnelCfgTorBridges,
    tunnelCfgTorEphemeralPrivate,
  ]);

  useEffect(() => {
    if (tunnelStatus.mode !== 'off') {
      lastNonOffModeRef.current = tunnelStatus.mode;
    } else if (tunnelConfig.mode !== 'off') {
      lastNonOffModeRef.current = tunnelConfig.mode;
    }
  }, [tunnelStatus.mode, tunnelConfig.mode]);

  useEffect(() => {
    let active = true;
    const startEpoch = statusEpochRef.current;
    const unsub = api.on.tunnelStatusChanged((next) => {
      if (!next) return;
      statusEpochRef.current += 1;
      const prevState = prevStateRef.current;
      prevStateRef.current = next.state;
      setTunnelStatus(next);
      if (next.mode !== 'off') {
        lastNonOffModeRef.current = next.mode;
      }
      if (next.mode === 'tor' && next.state === 'connected' && prevState !== 'connected') {
        telemetryDispatch?.showToast(
          translateCached(langRef.current, 'tunnel.toastTorConnected'),
          'shield'
        );
      }
    });

    api.tunnel
      .getStatus()
      .then((status) => {
        if (!active || !status || statusEpochRef.current !== startEpoch) return;
        setTunnelStatus(status);
        prevStateRef.current = status.state;
        if (status.mode !== 'off') {
          lastNonOffModeRef.current = status.mode;
        }
      })
      .catch(() => {});

    return () => {
      active = false;
      unsub();
    };
  }, [api, telemetryDispatch]);

  const setTunnelMode = useCallback(
    async (mode: TunnelMode): Promise<TunnelStatus | null> => {
      const startEpoch = statusEpochRef.current;
      const startSettingsSeq = settingsDispatch?.settingsPushedSeqRef?.current ?? 0;
      try {
        const next = await api.tunnel.setMode(mode);
        if (!mountedRef.current) return next;
        if (statusEpochRef.current === startEpoch) {
          statusEpochRef.current += 1;
          setTunnelStatus(next);
          prevStateRef.current = next.state;
          if (next.mode !== 'off') {
            lastNonOffModeRef.current = next.mode;
          }
        }
        setLastTestResult(null);
        if (
          settingsDispatch &&
          (!settingsDispatch.settingsPushedSeqRef ||
            settingsDispatch.settingsPushedSeqRef.current === startSettingsSeq)
        ) {
          settingsDispatch.setSettings((prev) => ({
            ...prev,
            tunnel: {
              ...(prev.tunnel ?? DEFAULT_TUNNEL_CONFIG),
              mode: next.mode,
            },
          }));
        }
        if (next.mode === 'off') {
          telemetryDispatch?.showToast(
            translateCached(langRef.current, 'tunnel.toastOff'),
            'info'
          );
        } else if (next.mode === 'doh') {
          const dohMsg = translateCached(langRef.current, 'tunnel.toastDoh');
          telemetryDispatch?.showToast(
            dohMsg === 'tunnel.toastDoh'
              ? translateCached(langRef.current, 'tunnel.toastConfigSaved')
              : dohMsg,
            'shield'
          );
        } else if (next.mode === 'fast-dpi') {
          telemetryDispatch?.showToast(
            translateCached(langRef.current, 'tunnel.toastFastDpi'),
            'shield'
          );
        } else if (next.mode === 'proxy') {
          telemetryDispatch?.showToast(
            translateCached(langRef.current, 'tunnel.toastProxy'),
            'shield'
          );
        } else if (next.mode === 'tor') {
          telemetryDispatch?.showToast(
            translateCached(
              langRef.current,
              next.state === 'connected' ? 'tunnel.toastTorConnected' : 'tunnel.toastTorConnecting'
            ),
            next.state === 'connected' ? 'shield' : 'info'
          );
        }
        return next;
      } catch {
        telemetryDispatch?.showToast(
          translateCached(langRef.current, 'common.actionFailed'),
          'error'
        );
        return null;
      }
    },
    [api, settingsDispatch, telemetryDispatch]
  );

  const quickToggleTunnel = useCallback(async (): Promise<TunnelStatus | null> => {
    const targetMode: TunnelMode =
      tunnelModeRef.current === 'off' ? lastNonOffModeRef.current || 'fast-dpi' : 'off';
    return setTunnelMode(targetMode);
  }, [setTunnelMode]);

  const updateTunnelConfig = useCallback(
    async (patch: Partial<TunnelConfig>): Promise<TunnelStatus | null> => {
      const startEpoch = statusEpochRef.current;
      const startSettingsSeq = settingsDispatch?.settingsPushedSeqRef?.current ?? 0;
      try {
        const next = await api.tunnel.updateConfig(patch);
        if (!mountedRef.current) return next;
        if (statusEpochRef.current === startEpoch) {
          statusEpochRef.current += 1;
          setTunnelStatus(next);
          prevStateRef.current = next.state;
        }
        if (
          settingsDispatch &&
          (!settingsDispatch.settingsPushedSeqRef ||
            settingsDispatch.settingsPushedSeqRef.current === startSettingsSeq)
        ) {
          settingsDispatch.setSettings((prev) => {
            const prevTunnel = prev.tunnel ?? DEFAULT_TUNNEL_CONFIG;
            const cc =
              typeof patch.torExitCountry === 'string'
                ? patch.torExitCountry.trim().toUpperCase()
                : undefined;
            return {
              ...prev,
              tunnel: {
                ...prevTunnel,
                mode: next.mode,
                ...(patch.autoConnectOnStart !== undefined
                  ? { autoConnectOnStart: Boolean(patch.autoConnectOnStart) }
                  : {}),
                ...(patch.dpiSplitSni !== undefined
                  ? { dpiSplitSni: Boolean(patch.dpiSplitSni) }
                  : {}),
                ...(patch.dpiChunkSize !== undefined &&
                Number.isFinite(Number(patch.dpiChunkSize))
                  ? {
                      dpiChunkSize: Math.round(
                        Math.min(32, Math.max(1, Number(patch.dpiChunkSize)))
                      ),
                    }
                  : {}),
                ...(patch.blockLanInTor !== undefined
                  ? { blockLanInTor: Boolean(patch.blockLanInTor) }
                  : {}),
                ...(next.torExitCountry !== undefined
                  ? { torExitCountry: next.torExitCountry }
                  : cc !== undefined
                    ? { torExitCountry: /^[A-Z]{2}$/.test(cc) ? cc : '' }
                    : {}),
                ...(next.customProxyDisplay !== undefined
                  ? { customProxyUrl: next.customProxyDisplay }
                  : {}),
                ...(next.torBridges !== undefined
                  ? { torBridges: next.torBridges }
                  : patch.torBridges !== undefined
                    ? { torBridges: patch.torBridges }
                    : {}),
                ...(next.torEphemeralPrivate !== undefined
                  ? { torEphemeralPrivate: Boolean(next.torEphemeralPrivate) }
                  : patch.torEphemeralPrivate !== undefined
                    ? { torEphemeralPrivate: Boolean(patch.torEphemeralPrivate) }
                    : {}),
              },
            };
          });
        }
        telemetryDispatch?.showToast(
          translateCached(langRef.current, 'tunnel.toastConfigSaved'),
          'shield'
        );
        return next;
      } catch {
        telemetryDispatch?.showToast(
          translateCached(langRef.current, 'common.actionFailed'),
          'error'
        );
        return null;
      }
    },
    [api, settingsDispatch, telemetryDispatch]
  );

  const newTorCircuit = useCallback(async (): Promise<boolean> => {
    try {
      const res = await api.tunnel.newTorCircuit();
      const ok = Boolean(res?.ok);
      if (ok) {
        telemetryDispatch?.showToast(
          translateCached(langRef.current, 'tunnel.toastNewCircuit'),
          'shield'
        );
      } else {
        telemetryDispatch?.showToast(
          translateCached(langRef.current, 'common.actionFailed'),
          'error'
        );
      }
      return ok;
    } catch {
      telemetryDispatch?.showToast(
        translateCached(langRef.current, 'common.actionFailed'),
        'error'
      );
      return false;
    }
  }, [api, telemetryDispatch]);

  const testTunnelConnection = useCallback(async (): Promise<TunnelTestResult | null> => {
    setTunnelTesting(true);
    try {
      const res = await api.tunnel.testConnection();
      setLastTestResult(res);
      if (res.ok) {
        const msg =
          typeof res.latencyMs === 'number'
            ? translateCached(langRef.current, 'tunnel.toastTestOk', { ms: res.latencyMs })
            : translateCached(langRef.current, 'tunnel.testSuccessNoMs');
        telemetryDispatch?.showToast(msg, 'success');
      } else {
        telemetryDispatch?.showToast(
          translateCached(langRef.current, 'tunnel.toastTestFailed'),
          'error'
        );
      }
      return res;
    } catch {
      telemetryDispatch?.showToast(
        translateCached(langRef.current, 'tunnel.toastTestFailed'),
        'error'
      );
      return null;
    } finally {
      setTunnelTesting(false);
    }
  }, [api, telemetryDispatch]);

  const value = useMemo<TunnelContextValue>(
    () => ({
      tunnelStatus,
      tunnelConfig,
      tunnelTesting,
      lastTestResult,
      setTunnelMode,
      quickToggleTunnel,
      updateTunnelConfig,
      newTorCircuit,
      testTunnelConnection,
    }),
    [
      tunnelStatus,
      tunnelConfig,
      tunnelTesting,
      lastTestResult,
      setTunnelMode,
      quickToggleTunnel,
      updateTunnelConfig,
      newTorCircuit,
      testTunnelConnection,
    ]
  );

  return <TunnelContext.Provider value={value}>{children}</TunnelContext.Provider>;
};

export const ExtensionsProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const settingsDispatch = useContext(SettingsDispatchContext);
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;

  const [extensions, setExtensions] = useState<InstalledExtension[]>([]);
  const [extensionsLoading, setExtensionsLoading] = useState(false);
  const epochRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    let active = true;
    const startEpoch = epochRef.current;
    const unsub = api.on.extensionsUpdated((manifest) => {
      epochRef.current += 1;
      setExtensions(Array.isArray(manifest?.extensions) ? manifest.extensions : []);
    });

    api.extensions
      .list()
      .then((manifest) => {
        if (active && epochRef.current === startEpoch) {
          setExtensions(Array.isArray(manifest?.extensions) ? manifest.extensions : []);
        }
      })
      .catch(() => {});

    return () => {
      active = false;
      unsub();
    };
  }, [api]);

  const refreshExtensions = useCallback(async (): Promise<InstalledExtension[]> => {
    const reqEpoch = ++epochRef.current;
    setExtensionsLoading(true);
    try {
      const manifest = await api.extensions.list();
      const list = Array.isArray(manifest?.extensions) ? manifest.extensions : [];
      if (mountedRef.current && epochRef.current === reqEpoch) {
        setExtensions(list);
      }
      return list;
    } catch {
      return [];
    } finally {
      if (mountedRef.current) setExtensionsLoading(false);
    }
  }, [api]);

  const installUnpackedExtension = useCallback(
    async (path?: string): Promise<ExtensionInstallResult | null> => {
      try {
        const res = await api.extensions.installUnpacked(path);
        if (res?.manifest && mountedRef.current) {
          epochRef.current += 1;
          setExtensions(Array.isArray(res.manifest.extensions) ? res.manifest.extensions : []);
        }
        return res;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
        return null;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const installArchiveExtension = useCallback(
    async (path?: string): Promise<ExtensionInstallResult | null> => {
      try {
        const res = await api.extensions.installArchive(path);
        if (res?.manifest && mountedRef.current) {
          epochRef.current += 1;
          setExtensions(Array.isArray(res.manifest.extensions) ? res.manifest.extensions : []);
        }
        return res;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
        return null;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const toggleExtension = useCallback(
    async (id: string, enabled: boolean): Promise<boolean> => {
      try {
        const manifest = await api.extensions.toggle(id, enabled);
        if (mountedRef.current) {
          epochRef.current += 1;
          setExtensions(Array.isArray(manifest?.extensions) ? manifest.extensions : []);
        }
        return true;
      } catch {
        telemetryDispatch?.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
        return false;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const removeExtension = useCallback(
    async (id: string): Promise<boolean> => {
      try {
        const manifest = await api.extensions.remove(id);
        if (mountedRef.current) {
          epochRef.current += 1;
          setExtensions(Array.isArray(manifest?.extensions) ? manifest.extensions : []);
        }
        return true;
      } catch {
        telemetryDispatch?.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
        return false;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const value = useMemo<ExtensionsContextValue>(
    () => ({
      extensions,
      extensionsLoading,
      refreshExtensions,
      installUnpackedExtension,
      installArchiveExtension,
      toggleExtension,
      removeExtension,
    }),
    [
      extensions,
      extensionsLoading,
      refreshExtensions,
      installUnpackedExtension,
      installArchiveExtension,
      toggleExtension,
      removeExtension,
    ]
  );

  return <ExtensionsContext.Provider value={value}>{children}</ExtensionsContext.Provider>;
};

export const ProfilesProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const settingsDispatch = useContext(SettingsDispatchContext);
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;

  const [profilesManifest, setProfilesManifest] = useState<ProfilesManifest>(
    DEFAULT_PROFILES_MANIFEST
  );
  const epochRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    let active = true;
    const startEpoch = epochRef.current;
    const unsub = api.on.profilesUpdated((manifest) => {
      if (!manifest) return;
      epochRef.current += 1;
      setProfilesManifest(manifest);
    });

    api.profiles
      .list()
      .then((manifest) => {
        if (active && manifest && epochRef.current === startEpoch) {
          setProfilesManifest(manifest);
        }
      })
      .catch(() => {});

    return () => {
      active = false;
      unsub();
    };
  }, [api]);

  const refreshProfiles = useCallback(async (): Promise<ProfilesManifest | null> => {
    const reqEpoch = ++epochRef.current;
    try {
      const manifest = await api.profiles.list();
      if (mountedRef.current && epochRef.current === reqEpoch) {
        setProfilesManifest(manifest);
      }
      return manifest;
    } catch {
      return null;
    }
  }, [api]);

  const createProfile = useCallback(
    async (
      input: string | { name: string; avatarColor?: string; avatarEmoji?: string }
    ): Promise<BrowserProfile | null> => {
      try {
        const created = await api.profiles.create(input);
        const manifest = await api.profiles.list().catch(() => null);
        if (manifest && mountedRef.current) {
          epochRef.current += 1;
          setProfilesManifest(manifest);
        }
        return created;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
        return null;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const updateProfile = useCallback(
    async (patch: {
      id: string;
      name?: string;
      avatarColor?: string;
      avatarEmoji?: string;
    }): Promise<BrowserProfile | null> => {
      try {
        const updated = await api.profiles.update(patch);
        const manifest = await api.profiles.list().catch(() => null);
        if (manifest && mountedRef.current) {
          epochRef.current += 1;
          setProfilesManifest(manifest);
        }
        return updated;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
        return null;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const deleteProfile = useCallback(
    async (id: string): Promise<boolean> => {
      try {
        const manifest = await api.profiles.delete(id);
        if (mountedRef.current) {
          epochRef.current += 1;
          setProfilesManifest(manifest);
        }
        return true;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
        return false;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const switchProfile = useCallback(
    async (id: string): Promise<ProfileSwitchResult | null> => {
      try {
        const res = await api.profiles.switch(id);
        if (res?.manifest && mountedRef.current) {
          epochRef.current += 1;
          setProfilesManifest(res.manifest);
        }
        return res;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
        return null;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const profiles = profilesManifest.profiles;
  const activeProfileId = profilesManifest.activeProfileId;
  const activeProfile = useMemo(
    () => profiles.find((p) => p.id === activeProfileId) ?? profiles[0] ?? null,
    [profiles, activeProfileId]
  );

  const value = useMemo<ProfilesContextValue>(
    () => ({
      profilesManifest,
      profiles,
      activeProfileId,
      activeProfile,
      refreshProfiles,
      createProfile,
      updateProfile,
      deleteProfile,
      switchProfile,
    }),
    [
      profilesManifest,
      profiles,
      activeProfileId,
      activeProfile,
      refreshProfiles,
      createProfile,
      updateProfile,
      deleteProfile,
      switchProfile,
    ]
  );

  return <ProfilesContext.Provider value={value}>{children}</ProfilesContext.Provider>;
};

export const SidebarAppProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const settingsDispatch = useContext(SettingsDispatchContext);
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;

  const [sidebarAppState, setSidebarAppState] = useState<SidebarAppState>(
    DEFAULT_SIDEBAR_APP_STATE
  );
  const epochRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    let active = true;
    const startEpoch = epochRef.current;
    const unsub = api.on.sidebarUpdated((state) => {
      if (!state) return;
      epochRef.current += 1;
      setSidebarAppState(state);
    });

    api.sidebar
      .getState()
      .then((state) => {
        if (active && state && epochRef.current === startEpoch) {
          setSidebarAppState(state);
        }
      })
      .catch(() => {});

    return () => {
      active = false;
      unsub();
    };
  }, [api]);

  const openSidebarApp = useCallback(
    async (appId: string, url: string, width?: number): Promise<SidebarAppState | null> => {
      try {
        const next = await api.sidebar.openApp({ appId, url, width });
        if (mountedRef.current) {
          epochRef.current += 1;
          setSidebarAppState(next);
        }
        return next;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
        return null;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const closeSidebarApp = useCallback(async (): Promise<SidebarAppState | null> => {
    try {
      const next = await api.sidebar.closeApp();
      if (mountedRef.current) {
        epochRef.current += 1;
        setSidebarAppState(next);
      }
      return next;
    } catch {
      return null;
    }
  }, [api]);

  const resizeSidebarApp = useCallback(
    async (width: number): Promise<SidebarAppState | null> => {
      try {
        const next = await api.sidebar.resize(width);
        if (mountedRef.current) {
          epochRef.current += 1;
          setSidebarAppState(next);
        }
        return next;
      } catch {
        return null;
      }
    },
    [api]
  );

  const navigateSidebarApp = useCallback(
    async (url: string): Promise<SidebarAppState | null> => {
      try {
        const next = await api.sidebar.navigate(url);
        if (mountedRef.current) {
          epochRef.current += 1;
          setSidebarAppState(next);
        }
        return next;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
        return null;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const value = useMemo<SidebarAppContextValue>(
    () => ({
      sidebarAppState,
      openSidebarApp,
      closeSidebarApp,
      resizeSidebarApp,
      navigateSidebarApp,
    }),
    [sidebarAppState, openSidebarApp, closeSidebarApp, resizeSidebarApp, navigateSidebarApp]
  );

  return <SidebarAppContext.Provider value={value}>{children}</SidebarAppContext.Provider>;
};

export const VaultAutofillProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const settingsDispatch = useContext(SettingsDispatchContext);
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;

  const [vaultCards, setVaultCards] = useState<VaultCardSummary[]>([]);
  const [vaultAddresses, setVaultAddresses] = useState<VaultAddress[]>([]);
  const [inlineAutofillPrompt, setInlineAutofillPrompt] = useState<InlineAutofillRequest | null>(
    null
  );
  const epochRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const refreshVaultCardsAndAddresses = useCallback(async () => {
    const reqEpoch = ++epochRef.current;
    try {
      const [cards, addresses] = await Promise.all([
        api.vault.getCards().catch(() => [] as VaultCardSummary[]),
        api.vault.getAddresses().catch(() => [] as VaultAddress[]),
      ]);
      if (mountedRef.current && epochRef.current === reqEpoch) {
        setVaultCards(Array.isArray(cards) ? cards : []);
        setVaultAddresses(Array.isArray(addresses) ? addresses : []);
      }
    } catch {
      // ignore
    }
  }, [api]);

  useEffect(() => {
    let active = true;
    const startEpoch = epochRef.current;
    const unsubs = [
      api.on.vaultCardsUpdated((cards) => {
        epochRef.current += 1;
        setVaultCards(Array.isArray(cards) ? cards : []);
      }),
      api.on.vaultAddressesUpdated((addresses) => {
        epochRef.current += 1;
        setVaultAddresses(Array.isArray(addresses) ? addresses : []);
      }),
      api.on.inlineAutofillRequested((req) => {
        setInlineAutofillPrompt(req ?? null);
      }),
      api.on.dismissOverlays(() => {
        setInlineAutofillPrompt(null);
      }),
      api.on.vaultStatus((status) => {
        if (!status?.unlocked) {
          epochRef.current += 1;
          setVaultCards([]);
          setVaultAddresses([]);
          setInlineAutofillPrompt(null);
        } else {
          void refreshVaultCardsAndAddresses();
        }
      }),
    ];

    api.vault
      .getStatus()
      .then((status) => {
        if (active && status?.unlocked && epochRef.current === startEpoch) {
          void refreshVaultCardsAndAddresses();
        }
      })
      .catch(() => {});

    return () => {
      active = false;
      unsubs.forEach((u) => u());
    };
  }, [api, refreshVaultCardsAndAddresses]);

  const getVaultCard = useCallback(
    async (id: string): Promise<VaultCard | null> => {
      try {
        return await api.vault.getCard(id);
      } catch {
        return null;
      }
    },
    [api]
  );

  const saveVaultCard = useCallback(
    async (card: VaultCardInput): Promise<VaultCardSummary | null> => {
      try {
        const saved = await api.vault.saveCard(card);
        const list = await api.vault.getCards().catch(() => null);
        if (list && mountedRef.current) {
          epochRef.current += 1;
          setVaultCards(list);
        }
        return saved;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
        return null;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const deleteVaultCard = useCallback(
    async (id: string): Promise<boolean> => {
      try {
        const ok = await api.vault.deleteCard(id);
        const list = await api.vault.getCards().catch(() => null);
        if (list && mountedRef.current) {
          epochRef.current += 1;
          setVaultCards(list);
        }
        return ok;
      } catch {
        telemetryDispatch?.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
        return false;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const saveVaultAddress = useCallback(
    async (address: VaultAddressInput): Promise<VaultAddress | null> => {
      try {
        const saved = await api.vault.saveAddress(address);
        const list = await api.vault.getAddresses().catch(() => null);
        if (list && mountedRef.current) {
          epochRef.current += 1;
          setVaultAddresses(list);
        }
        return saved;
      } catch (err) {
        const msg =
          err instanceof Error && err.message.trim()
            ? err.message
            : translateCached(langRef.current, 'common.actionFailed');
        telemetryDispatch?.showToast(msg, 'error');
        return null;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const deleteVaultAddress = useCallback(
    async (id: string): Promise<boolean> => {
      try {
        const ok = await api.vault.deleteAddress(id);
        const list = await api.vault.getAddresses().catch(() => null);
        if (list && mountedRef.current) {
          epochRef.current += 1;
          setVaultAddresses(list);
        }
        return ok;
      } catch {
        telemetryDispatch?.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
        return false;
      }
    },
    [api, telemetryDispatch, langRef]
  );

  const triggerInlineAutofill = useCallback(
    async (params: {
      tabId?: string;
      kind: InlineAutofillKind;
      itemId?: string;
    }): Promise<InlineAutofillResult> => {
      try {
        const res = await api.vault.autofillInline(params);
        if (res.ok) {
          setInlineAutofillPrompt(null);
        }
        return res;
      } catch {
        return { ok: false, reason: 'ipc-error' };
      }
    },
    [api]
  );

  const dismissInlineAutofillPrompt = useCallback(() => {
    setInlineAutofillPrompt(null);
  }, []);

  const value = useMemo<VaultAutofillContextValue>(
    () => ({
      vaultCards,
      vaultAddresses,
      inlineAutofillPrompt,
      refreshVaultCardsAndAddresses,
      getVaultCard,
      saveVaultCard,
      deleteVaultCard,
      saveVaultAddress,
      deleteVaultAddress,
      triggerInlineAutofill,
      dismissInlineAutofillPrompt,
    }),
    [
      vaultCards,
      vaultAddresses,
      inlineAutofillPrompt,
      refreshVaultCardsAndAddresses,
      getVaultCard,
      saveVaultCard,
      deleteVaultCard,
      saveVaultAddress,
      deleteVaultAddress,
      triggerInlineAutofill,
      dismissInlineAutofillPrompt,
    ]
  );

  return <VaultAutofillContext.Provider value={value}>{children}</VaultAutofillContext.Provider>;
};
