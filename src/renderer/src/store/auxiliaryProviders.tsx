import React, { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { AppUpdateState, ReaderModeContent, ScreenshotResult } from '@shared/types';
import type {
  ForgetfulDomainToggleResult,
  PermissionDecision,
  PermissionPromptPayload,
  VaultAutofillStatePayload,
  VaultPasswordPromptPayload,
} from '@shared/security-types';
import { normalizeLang, translateCached } from '../i18n/localeCache';
import type { LanguageCode } from '../i18n/types';
import {
  AppUpdateContext,
  DEFAULT_APP_UPDATE_STATE,
  OmniboxOverlayContext,
  OmniboxOverlayDispatchContext,
  OverlayContext,
  OverlayDispatchContext,
  PermissionPromptContext,
  SettingsDispatchContext,
  TelemetryDispatchContext,
} from './contexts';
import type {
  ActivePopover,
  AppUpdateContextValue,
  ExtendedSidebarPanel,
  OmniboxOverlayContextValue,
  OmniboxOverlayInternalDispatch,
  OverlayContextValue,
  OverlayInternalDispatch,
  PermissionPromptContextValue,
  TabContextMenuState,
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

export const OverlayProvider: React.FC<{ api: AetherAPI; children: React.ReactNode }> = ({
  api,
  children,
}) => {
  const omniboxDispatch = useContext(OmniboxOverlayDispatchContext);
  const [sidebarPanel, setSidebarPanel] = useState<ExtendedSidebarPanel>('none');
  const [verticalTabsCollapsed, setVerticalTabsCollapsed] = useState(false);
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
      setFindBarOpen((wasOpen) => {
        if (wasOpen && activeTabId) {
          api.tabs.stopFind(activeTabId).catch(() => {});
        }
        return false;
      });
    },
    [api, omniboxDispatch]
  );

  useEffect(() => {
    const unsubs = [
      api.on.dismissOverlays(() => closeAllOverlays()),
      api.on.vaultPasswordPrompt((payload) => {
        setPasswordPrompt(payload);
        if (payload) {
          setActivePopover('password');
        } else {
          setActivePopover((prev) => (prev === 'password' ? 'none' : prev));
        }
      }),
      api.on.vaultAutofillState((payload) => {
        setAutofillState(payload);
        if (payload?.showPicker && !payload.locked && payload.entries.length > 0) {
          setActivePopover('password');
        }
      }),
    ];
    return () => unsubs.forEach((u) => u());
  }, [api, closeAllOverlays]);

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
    }),
    []
  );

  const value = useMemo<OverlayContextValue>(
    () => ({
      sidebarPanel,
      setSidebarPanel,
      toggleSidebarPanel,
      verticalTabsCollapsed,
      setVerticalTabsCollapsed,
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
      lastScreenshot,
      setLastScreenshot,
      readerContent,
      setReaderContent,
      tabContextMenu,
      setTabContextMenu,
      hasOverlay,
      passwordPrompt,
      setPasswordPrompt,
      autofillState,
      setAutofillState,
      closeAllOverlays,
    }),
    [
      sidebarPanel,
      toggleSidebarPanel,
      verticalTabsCollapsed,
      activePopover,
      focusOmnibox,
      commandPaletteOpen,
      findBarOpen,
      clearDataModalOpen,
      zenMode,
      visualSwitcherOpen,
      qrModalOpen,
      regionCaptureOpen,
      lastScreenshot,
      readerContent,
      tabContextMenu,
      hasOverlay,
      passwordPrompt,
      autofillState,
      closeAllOverlays,
    ]
  );

  return (
    <OverlayDispatchContext.Provider value={dispatch}>
      <OverlayContext.Provider value={value}>{children}</OverlayContext.Provider>
    </OverlayDispatchContext.Provider>
  );
};

export const PermissionPromptProvider: React.FC<{ api: AetherAPI; children: React.ReactNode }> = ({
  api,
  children,
}) => {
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

export const AppUpdateProvider: React.FC<{ api: AetherAPI; children: React.ReactNode }> = ({
  api,
  children,
}) => {
  const telemetryDispatch = useContext(TelemetryDispatchContext);
  const settingsDispatch = useContext(SettingsDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;
  const [updateState, setUpdateState] = useState<AppUpdateState>(DEFAULT_APP_UPDATE_STATE);
  const [bannerDismissed, setBannerDismissed] = useState(false);

  useEffect(() => {
    let active = true;
    api.updater
      .getState()
      .then((state) => {
        if (active && state) setUpdateState(state);
      })
      .catch((err) => {
        console.warn('[useBrowserStore] Failed to load updater state:', err);
      });

    const unsub = api.on.appUpdateState((next) => {
      setUpdateState(next);
      if (next.status === 'available' || next.status === 'ready') {
        setBannerDismissed(false);
      }
    });
    return () => {
      active = false;
      unsub();
    };
  }, [api]);

  const dismissBanner = useCallback(() => setBannerDismissed(true), []);

  const checkForUpdates = useCallback(async () => {
    setBannerDismissed(false);
    try {
      const next = await api.updater.check();
      setUpdateState(next);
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
    try {
      const next = await api.updater.download();
      setUpdateState(next);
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
