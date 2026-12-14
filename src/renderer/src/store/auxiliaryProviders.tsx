import React, { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { AppUpdateState, ReaderModeContent, ScreenshotResult } from '@shared/types';
import type {
  ForgetfulDomainToggleResult,
  PermissionDecision,
  PermissionPromptPayload,
  TunnelConfig,
  TunnelMode,
  TunnelStatus,
  TunnelTestResult,
  VaultAutofillStatePayload,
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
  DEFAULT_TUNNEL_CONFIG,
  DEFAULT_TUNNEL_STATUS,
  OmniboxOverlayContext,
  OmniboxOverlayDispatchContext,
  OverlayCoreContext,
  OverlayDispatchContext,
  PermissionPromptContext,
  SettingsContext,
  SettingsCoreContext,
  SettingsDispatchContext,
  TelemetryDispatchContext,
  TunnelContext,
  useApi,
} from './contexts';
import type {
  ActivePopover,
  AppUpdateContextValue,
  AutofillOverlayContextValue,
  CutoutVersionContextValue,
  ExtendedSidebarPanel,
  OmniboxOverlayContextValue,
  OmniboxOverlayInternalDispatch,
  OverlayCoreContextValue,
  OverlayInternalDispatch,
  PermissionPromptContextValue,
  TabContextMenuState,
  TunnelContextValue,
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
      if (findBarOpenRef.current && activeTabId) {
        api.tabs.stopFind(activeTabId).catch(() => {});
      }
      findBarOpenRef.current = false;
      setFindBarOpen(false);
      runRegisteredDismissHandlers();
    },
    [api, omniboxDispatch, runRegisteredDismissHandlers]
  );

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
    ];
    return () => unsubs.forEach((u) => u());
  }, [api, dismissFloatingOverlays]);

  // Full-viewport overlays (Reader Mode, Region Capture) hide child WebView2; floating popovers/dropdowns/menus
  // render live at 60 FPS over playing video via Win32 SetWindowRgn cutouts (`setOverlayCutouts`).
  const hasOverlay = readerContent !== null || regionCaptureOpen;

  useEffect(() => {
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
