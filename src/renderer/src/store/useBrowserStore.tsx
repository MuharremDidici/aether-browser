import React, { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES, TAB_GROUP_COLORS } from '@shared/constants';
import type {
  Bookmark,
  BrowserSettings,
  DownloadItem,
  FindInPageResult,
  SiteBoostConfig,
  SplitViewState,
  SystemMetrics,
  Tab,
  TabGroup,
  TabGroupColor,
  ThemeMode,
  TranslateStatePayload,
  WindowState,
  Workspace,
} from '@shared/types';
import type { BlockedRequestEvent, ShieldStats, SiteSecurityInfo } from '@shared/security-types';
import { compileBoostCss, getAetherAPI, normalizeBoostConfig } from '../services/aetherClient';
import {
  collectDownloadNotifications,
  seedDownloadNotificationSets,
} from '../utils/downloads';
import {
  applyThemeToDocument,
  getSavedAccentId,
  getSavedCustomAccentHex,
  resolveThemePolarity,
  saveAccentId,
  saveCustomAccentHex,
} from '../utils/theme';
import { normalizeLang, translateCached } from '../i18n/localeCache';
import type { LanguageCode } from '../i18n/types';
import {
  AppUpdateProvider,
  OmniboxOverlayProvider,
  OverlayProvider,
  PermissionPromptProvider,
  TunnelProvider,
} from './auxiliaryProviders';
import {
  BookmarksContext,
  DEFAULT_SHIELD_STATS,
  DownloadsContext,
  FindResultContext,
  FocusTimerContext,
  MetricsContext,
  OverlayDispatchContext,
  SettingsContext,
  SettingsDispatchContext,
  ShieldStatsContext,
  SiteSecurityContext,
  StatusBarContext,
  TabsCoreContext,
  TelemetryDispatchContext,
  ToastActionsContext,
  ToastListContext,
  TranslateStatesContext,
  WindowStateContext,
  resolveEffectiveThemeAndAccent,
} from './contexts';
import type {
  BookmarksContextValue,
  DownloadsContextValue,
  FindResultContextValue,
  FocusTimerContextValue,
  FocusTimerState,
  MetricsContextValue,
  SettingsContextValue,
  SettingsInternalDispatch,
  ShieldStatsContextValue,
  SiteSecurityContextValue,
  StatusBarContextValue,
  TabsCoreContextValue,
  TelemetryInternalDispatch,
  ToastActionsContextValue,
  ToastItem,
  ToastListContextValue,
  ToastTone,
  TranslateStatesContextValue,
  WindowStateContextValue,
} from './types';

export * from './types';
export * from './contexts';

// ---------------------------------------------------------------------------
// Core Providers (Settings, Telemetry, Tabs)
// ---------------------------------------------------------------------------

interface ErrorNotifierProps {
  onError?: (msg: string) => void;
}

const SettingsProvider: React.FC<{ api: AetherAPI; children: React.ReactNode } & ErrorNotifierProps> = ({
  api,
  onError,
  children,
}) => {
  const [settings, setSettings] = useState<BrowserSettings>(DEFAULT_SETTINGS);
  const [accentId, setAccentIdState] = useState<string>(() => getSavedAccentId());
  const [customAccentHex, setCustomAccentHexState] = useState<string>(() =>
    getSavedCustomAccentHex()
  );
  const [boosts, setBoosts] = useState<Record<string, SiteBoostConfig>>({});
  const [workspaceThemeOverride, setWorkspaceThemeOverrideState] = useState<{
    themeOverride?: ThemeMode | '';
    accentOverride?: string;
    workspaceColor?: TabGroupColor;
  }>({});
  const [scheduleTick, setScheduleTick] = useState(0);
  const langRef = useRef<LanguageCode>(normalizeLang(settings.language));
  langRef.current = normalizeLang(settings.language);
  const onErrorRef = useRef(onError);
  onErrorRef.current = onError;

  const setWorkspaceThemeOverride = useCallback(
    (themeOverride?: ThemeMode | '', accentOverride?: string, workspaceColor?: TabGroupColor) => {
      setWorkspaceThemeOverrideState((prev) => {
        if (
          prev.themeOverride === themeOverride &&
          prev.accentOverride === accentOverride &&
          prev.workspaceColor === workspaceColor
        ) {
          return prev;
        }
        return { themeOverride, accentOverride, workspaceColor };
      });
    },
    []
  );

  const syncAccentFromSettings = useCallback((next: BrowserSettings) => {
    if (next.accentId) {
      setAccentIdState(next.accentId);
      saveAccentId(next.accentId);
    }
    if (typeof next.customAccentHex === 'string') {
      setCustomAccentHexState(next.customAccentHex);
      saveCustomAccentHex(next.customAccentHex);
    }
  }, []);

  const setAccentId = useCallback(
    (id: string) => {
      setAccentIdState(id);
      saveAccentId(id);
      setSettings((prev) => ({ ...prev, accentId: id }));
      api.settings.update({ accentId: id }).catch((err) => {
        console.warn('[useBrowserStore] Failed to update accentId:', err);
        onErrorRef.current?.(translateCached(langRef.current, 'common.actionFailed'));
      });
    },
    [api]
  );

  const setCustomAccentHex = useCallback(
    (hex: string) => {
      setCustomAccentHexState(hex);
      saveCustomAccentHex(hex);
      setSettings((prev) => ({ ...prev, customAccentHex: hex }));
      api.settings.update({ customAccentHex: hex }).catch((err) => {
        console.warn('[useBrowserStore] Failed to update customAccentHex:', err);
        onErrorRef.current?.(translateCached(langRef.current, 'common.actionFailed'));
      });
    },
    [api]
  );

  useEffect(() => {
    return api.on.settingsUpdated((next) => {
      setSettings(next);
      syncAccentFromSettings(next);
    });
  }, [api, syncAccentFromSettings]);

  // Lightweight 60s schedule ticker ONLY when themeScheduleEnabled is true
  useEffect(() => {
    if (!settings.themeScheduleEnabled) return;
    const id = setInterval(() => {
      setScheduleTick((n) => n + 1);
    }, 60_000);
    return () => clearInterval(id);
  }, [settings.themeScheduleEnabled]);

  useEffect(() => {
    if (typeof document === 'undefined') return;
    void scheduleTick;
    const ecoReduced = settings.eco.mode === 'eco' || settings.eco.mode === 'ultra-eco';
    const highContrast = Boolean(settings.highContrast);
    const { effectiveTheme, effectiveAccentId, effectiveCustomHex } =
      resolveEffectiveThemeAndAccent(
        settings,
        accentId,
        customAccentHex,
        workspaceThemeOverride
      );

    applyThemeToDocument(
      effectiveTheme,
      effectiveAccentId,
      ecoReduced,
      effectiveCustomHex,
      highContrast
    );

    const applyWorkspaceTint = (themeForPolarity: ThemeMode) => {
      if (workspaceThemeOverride.accentOverride?.trim()) return;
      const colorKey = workspaceThemeOverride.workspaceColor;
      if (!colorKey) return;
      const hex = TAB_GROUP_COLORS[colorKey]?.hex ?? '#6366f1';
      const r = parseInt(hex.slice(1, 3), 16);
      const g = parseInt(hex.slice(3, 5), 16);
      const b = parseInt(hex.slice(5, 7), 16);
      const alpha = resolveThemePolarity(themeForPolarity) === 'dark' ? 0.09 : 0.06;
      document.documentElement.style.setProperty(
        '--aether-workspace-tint',
        `rgba(${r}, ${g}, ${b}, ${alpha})`
      );
    };
    applyWorkspaceTint(effectiveTheme);

    if (
      effectiveTheme !== 'system' ||
      typeof window === 'undefined' ||
      typeof window.matchMedia !== 'function'
    ) {
      return;
    }

    const mql = window.matchMedia('(prefers-color-scheme: dark)');
    const onSystemThemeChange = () => {
      applyThemeToDocument(
        'system',
        effectiveAccentId,
        ecoReduced,
        effectiveCustomHex,
        highContrast
      );
      applyWorkspaceTint('system');
    };
    if (typeof mql.addEventListener === 'function') {
      mql.addEventListener('change', onSystemThemeChange);
      return () => mql.removeEventListener('change', onSystemThemeChange);
    }
    mql.addListener?.(onSystemThemeChange);
    return () => mql.removeListener?.(onSystemThemeChange);
  }, [
    settings,
    accentId,
    customAccentHex,
    workspaceThemeOverride,
    scheduleTick,
  ]);

  const updateSiteBoost = useCallback(
    async (origin: string, config: SiteBoostConfig, tabId?: string | null) => {
      const normalized = normalizeBoostConfig(origin, config);
      setBoosts((prev) => ({ ...prev, [origin]: normalized }));
      await api.boosts.save(origin, normalized);
      if (tabId) {
        await api.boosts.apply(tabId, compileBoostCss(normalized));
      }
    },
    [api]
  );

  const resetSiteBoost = useCallback(
    async (origin: string, tabId?: string | null) => {
      setBoosts((prev) => {
        const next = { ...prev };
        delete next[origin];
        return next;
      });
      await api.boosts.delete(origin);
      if (tabId) {
        await api.boosts.apply(tabId, '');
      }
    },
    [api]
  );

  const dispatch = useMemo<SettingsInternalDispatch>(
    () => ({ setSettings, setBoosts, syncAccentFromSettings, setWorkspaceThemeOverride, langRef }),
    [syncAccentFromSettings, setWorkspaceThemeOverride]
  );

  const value = useMemo<SettingsContextValue>(
    () => ({
      api,
      settings,
      accentId,
      setAccentId,
      customAccentHex,
      setCustomAccentHex,
      boosts,
      updateSiteBoost,
      resetSiteBoost,
    }),
    [
      api,
      settings,
      accentId,
      setAccentId,
      customAccentHex,
      setCustomAccentHex,
      boosts,
      updateSiteBoost,
      resetSiteBoost,
    ]
  );

  return (
    <SettingsDispatchContext.Provider value={dispatch}>
      <SettingsContext.Provider value={value}>{children}</SettingsContext.Provider>
    </SettingsDispatchContext.Provider>
  );
};

const TelemetryProvider: React.FC<{
  api: AetherAPI;
  toastRef?: React.MutableRefObject<(msg: string, tone?: ToastTone) => void>;
  children: React.ReactNode;
}> = ({ api, toastRef, children }) => {
  const settingsDispatch = useContext(SettingsDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang());
  const langRef = settingsDispatch?.langRef ?? fallbackLangRef;
  const [metrics, setMetrics] = useState<SystemMetrics | null>(null);
  const [shieldStats, setShieldStats] = useState<ShieldStats>(DEFAULT_SHIELD_STATS);
  const [recentBlocked, setRecentBlocked] = useState<BlockedRequestEvent[]>([]);
  const [statusBarText, setStatusBarText] = useState('');
  const [focusTimer, setFocusTimer] = useState<FocusTimerState>({
    running: false,
    secondsLeft: 25 * 60,
    presetMinutes: 25,
  });
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const toastSeqRef = useRef(0);
  const toastTimersRef = useRef<Map<number, ReturnType<typeof setTimeout>>>(new Map());

  const dismissToast = useCallback((id: number) => {
    const timer = toastTimersRef.current.get(id);
    if (timer !== undefined) {
      clearTimeout(timer);
      toastTimersRef.current.delete(id);
    }
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const showToast = useCallback((msg: string, tone: ToastTone = 'info') => {
    const id = ++toastSeqRef.current;
    let added = false;
    setToasts((prev) => {
      if (prev.some((item) => item.message === msg && item.tone === tone)) {
        return prev;
      }
      added = true;
      return [...prev.slice(-2), { id, message: msg, tone }];
    });
    if (!added) return;
    const timer = setTimeout(() => {
      toastTimersRef.current.delete(id);
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, 2200);
    toastTimersRef.current.set(id, timer);
  }, []);

  if (toastRef) {
    toastRef.current = showToast;
  }

  useEffect(() => {
    const timers = toastTimersRef.current;
    return () => {
      for (const timer of timers.values()) {
        clearTimeout(timer);
      }
      timers.clear();
    };
  }, []);

  useEffect(() => {
    const unsubs = [
      api.on.metricsUpdated((m) => setMetrics(m)),
      api.on.shieldStatsUpdated((s) => setShieldStats(s)),
      api.on.shieldBlockedRequest((ev) => {
        setRecentBlocked((prev) => [ev, ...prev].slice(0, 20));
        setShieldStats((prev) => ({
          ...prev,
          totalBlocked: prev.totalBlocked + 1,
          adBlockCount: prev.adBlockCount + (ev.category === 'ad' ? 1 : 0),
          trackerBlockCount: prev.trackerBlockCount + (ev.category === 'tracker' ? 1 : 0),
          cryptominerBlockCount:
            prev.cryptominerBlockCount + (ev.category === 'cryptominer' ? 1 : 0),
          malwareBlockCount: prev.malwareBlockCount + (ev.category === 'malware' ? 1 : 0),
        }));
      }),
      api.on.statusBarText((payload) => setStatusBarText(payload?.text ?? '')),
    ];
    return () => unsubs.forEach((u) => u());
  }, [api]);

  // Focus timer tick (ONLY runs when active — 0% CPU when paused/idle)
  useEffect(() => {
    if (!focusTimer.running) return;
    const id = setInterval(() => {
      setFocusTimer((prev) => {
        if (!prev.running) return prev;
        if (prev.secondsLeft <= 1) {
          showToast(translateCached(langRef.current, 'timer.done'), 'success');
          return { ...prev, running: false, secondsLeft: 0 };
        }
        return { ...prev, secondsLeft: prev.secondsLeft - 1 };
      });
    }, 1000);
    return () => clearInterval(id);
  }, [focusTimer.running, showToast]);

  const toggleFocusTimer = useCallback(() => {
    setFocusTimer((prev) => ({
      ...prev,
      secondsLeft: prev.secondsLeft === 0 ? prev.presetMinutes * 60 : prev.secondsLeft,
      running: !prev.running,
    }));
  }, []);

  const resetFocusTimer = useCallback(() => {
    setFocusTimer((prev) => ({
      ...prev,
      running: false,
      secondsLeft: prev.presetMinutes * 60,
    }));
  }, []);

  const setFocusTimerPreset = useCallback((minutes: number) => {
    setFocusTimer({ running: false, presetMinutes: minutes, secondsLeft: minutes * 60 });
  }, []);

  const dispatch = useMemo<TelemetryInternalDispatch>(
    () => ({ setMetrics, setShieldStats, showToast }),
    [showToast]
  );

  const metricsValue = useMemo<MetricsContextValue>(() => ({ metrics }), [metrics]);
  const shieldStatsValue = useMemo<ShieldStatsContextValue>(
    () => ({ shieldStats, recentBlocked }),
    [shieldStats, recentBlocked]
  );
  const toastActionsValue = useMemo<ToastActionsContextValue>(
    () => ({ showToast, dismissToast }),
    [showToast, dismissToast]
  );
  const toastListValue = useMemo<ToastListContextValue>(() => ({ toasts }), [toasts]);
  const focusTimerValue = useMemo<FocusTimerContextValue>(
    () => ({ focusTimer, toggleFocusTimer, resetFocusTimer, setFocusTimerPreset }),
    [focusTimer, toggleFocusTimer, resetFocusTimer, setFocusTimerPreset]
  );
  const statusBarValue = useMemo<StatusBarContextValue>(
    () => ({ statusBarText }),
    [statusBarText]
  );

  return (
    <TelemetryDispatchContext.Provider value={dispatch}>
      <ToastActionsContext.Provider value={toastActionsValue}>
        <ToastListContext.Provider value={toastListValue}>
          <StatusBarContext.Provider value={statusBarValue}>
            <FocusTimerContext.Provider value={focusTimerValue}>
              <MetricsContext.Provider value={metricsValue}>
                <ShieldStatsContext.Provider value={shieldStatsValue}>
                  {children}
                </ShieldStatsContext.Provider>
              </MetricsContext.Provider>
            </FocusTimerContext.Provider>
          </StatusBarContext.Provider>
        </ToastListContext.Provider>
      </ToastActionsContext.Provider>
    </TelemetryDispatchContext.Provider>
  );
};

const TabsProvider: React.FC<{ api: AetherAPI; children: React.ReactNode }> = ({
  api,
  children,
}) => {
  const settingsDispatch = useContext(SettingsDispatchContext)!;
  const telemetryDispatch = useContext(TelemetryDispatchContext)!;
  const overlayDispatch = useContext(OverlayDispatchContext)!;
  const langRef = settingsDispatch.langRef;

  const [ready, setReady] = useState(false);
  const [tabs, setTabs] = useState<Tab[]>([]);
  const [activeTabId, setActiveTabId] = useState<string | null>(null);
  const [tabGroups, setTabGroups] = useState<TabGroup[]>([]);
  const [workspaces, setWorkspaces] = useState<Workspace[]>(DEFAULT_WORKSPACES);
  const [activeWorkspaceId, setActiveWorkspaceId] = useState<string>(DEFAULT_WORKSPACES[0].id);
  const [splitView, setSplitView] = useState<SplitViewState>({
    enabled: false,
    leftTabId: null,
    rightTabId: null,
    activePane: 'left',
    ratio: 0.5,
  });
  const [windowState, setWindowState] = useState<WindowState>({
    isMaximized: false,
    isFullScreen: false,
    isFocused: true,
    width: 1280,
    height: 800,
  });
  const [activeSiteSecurity, setActiveSiteSecurity] = useState<SiteSecurityInfo | null>(null);
  const [downloads, setDownloads] = useState<DownloadItem[]>([]);
  const [hasUnreadDownload, setHasUnreadDownload] = useState(false);
  const downloadsBootstrappedRef = useRef(false);
  const notifiedStartedIdsRef = useRef<Set<string>>(new Set());
  const notifiedTerminalIdsRef = useRef<Set<string>>(new Set());
  const [bookmarks, setBookmarks] = useState<Bookmark[]>([]);
  const [findResult, setFindResult] = useState<FindInPageResult | null>(null);
  const [translateStates, setTranslateStates] = useState<Record<string, TranslateStatePayload>>({});
  const [uncleanShutdown, setUncleanShutdown] = useState(false);

  const tabsRef = useRef<Tab[]>(tabs);
  tabsRef.current = tabs;

  const dismissCrashBanner = useCallback(() => setUncleanShutdown(false), []);
  const clearUnreadDownload = useCallback(() => setHasUnreadDownload(false), []);

  const refreshBookmarks = useCallback(async () => {
    try {
      const list = await api.bookmarks.list();
      setBookmarks(list);
    } catch (err) {
      console.warn('[useBrowserStore] Failed to refresh bookmarks:', err);
      telemetryDispatch.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
    }
  }, [api, telemetryDispatch]);

  const activeTab = useMemo(
    () => tabs.find((t) => t.id === activeTabId && t.workspaceId === activeWorkspaceId) ?? null,
    [tabs, activeTabId, activeWorkspaceId]
  );

  const workspaceTabs = useMemo(
    () => tabs.filter((t) => t.workspaceId === activeWorkspaceId),
    [tabs, activeWorkspaceId]
  );

  const activeWorkspace = useMemo(
    () => workspaces.find((w) => w.id === activeWorkspaceId) ?? null,
    [workspaces, activeWorkspaceId]
  );

  const activeTabRef = useRef(activeTab);
  activeTabRef.current = activeTab;
  const workspaceTabsRef = useRef(workspaceTabs);
  workspaceTabsRef.current = workspaceTabs;

  const activeTabIdForSec = activeTab?.id ?? null;
  const activeTabUrlForSec = activeTab?.url ?? null;
  const secReqSeqRef = useRef(0);
  const autofillReqSeqRef = useRef(0);

  const refreshSiteSecurity = useCallback(async () => {
    const seq = ++secReqSeqRef.current;
    if (!activeTabIdForSec || !activeTabUrlForSec) {
      setActiveSiteSecurity(null);
      return;
    }
    try {
      const info = await api.security.getSiteInfo(activeTabUrlForSec, activeTabIdForSec);
      if (secReqSeqRef.current === seq) {
        setActiveSiteSecurity(info);
      }
    } catch {
      // keep previous state on transient lookup error
    }
  }, [api, activeTabIdForSec, activeTabUrlForSec]);

  // Initial bootstrap & IPC subscriptions for core browser state
  useEffect(() => {
    let mounted = true;

    async function fetchSnapshotWithRetry(): Promise<Awaited<ReturnType<typeof api.app.getSnapshot>>> {
      const delays = [200, 500];
      let lastErr: unknown = null;
      for (let attempt = 0; attempt <= delays.length; attempt++) {
        try {
          return await api.app.getSnapshot();
        } catch (err) {
          lastErr = err;
          if (!mounted || attempt >= delays.length) {
            throw err;
          }
          await new Promise((resolve) => setTimeout(resolve, delays[attempt]));
        }
      }
      throw lastErr;
    }

    async function bootstrap() {
      try {
        const [snapshot, bms, dls, met] = await Promise.all([
          fetchSnapshotWithRetry(),
          api.bookmarks.list().catch((err) => {
            console.warn('[useBrowserStore] Failed to load bookmarks:', err);
            return [] as Bookmark[];
          }),
          api.downloads.list().catch((err) => {
            console.warn('[useBrowserStore] Failed to load downloads:', err);
            return [] as DownloadItem[];
          }),
          api.performance.getMetrics().catch((err) => {
            console.warn('[useBrowserStore] Failed to load initial metrics:', err);
            return null;
          }),
        ]);
        if (!mounted) return;
        tabsRef.current = snapshot.tabs;
        setTabs(snapshot.tabs);
        setActiveTabId(snapshot.activeTabId);
        setTabGroups(snapshot.tabGroups);
        setWorkspaces(snapshot.workspaces);
        setActiveWorkspaceId(snapshot.activeWorkspaceId);
        setSplitView(snapshot.splitView);
        setWindowState(snapshot.windowState);
        setUncleanShutdown(Boolean(snapshot.uncleanShutdown));
        if (snapshot.activeSiteSecurity) setActiveSiteSecurity(snapshot.activeSiteSecurity);
        setBookmarks(bms);
        if (!downloadsBootstrappedRef.current) {
          seedDownloadNotificationSets(
            dls,
            notifiedStartedIdsRef.current,
            notifiedTerminalIdsRef.current
          );
          downloadsBootstrappedRef.current = true;
        }
        setDownloads(dls);
        settingsDispatch.setSettings(snapshot.settings);
        settingsDispatch.syncAccentFromSettings(snapshot.settings);
        telemetryDispatch.setShieldStats(snapshot.shieldStats);
        if (met) telemetryDispatch.setMetrics(met);
        api.boosts
          .list()
          .then((b) => mounted && settingsDispatch.setBoosts(b))
          .catch((err) => {
            console.warn('[useBrowserStore] Failed to load site boosts:', err);
          });
      } catch (err) {
        console.warn('[useBrowserStore] Bootstrap failed:', err);
      } finally {
        if (mounted) setReady(true);
      }
    }

    bootstrap();

    const unsubs = [
      api.on.tabsUpdated((payload) => {
        tabsRef.current = payload.tabs;
        setTabs(payload.tabs);
        setActiveTabId(payload.activeTabId);
      }),
      api.on.groupsUpdated((groups) => setTabGroups(groups)),
      api.on.workspacesUpdated((payload) => {
        setWorkspaces(payload.workspaces);
        setActiveWorkspaceId(payload.activeWorkspaceId);
        // Keep activeTabId consistent with the newly active workspace (null when empty)
        setActiveTabId((prevActiveId) => {
          const currentTabs = tabsRef.current;
          const prevStillInWs =
            prevActiveId &&
            currentTabs.some(
              (t) => t.id === prevActiveId && t.workspaceId === payload.activeWorkspaceId
            );
          if (prevStillInWs) return prevActiveId;
          const firstInWs = currentTabs.find(
            (t) => t.workspaceId === payload.activeWorkspaceId
          );
          return firstInWs?.id ?? null;
        });
      }),
      api.on.splitViewUpdated((state) => setSplitView(state)),
      api.on.windowStateUpdated((state) => setWindowState(state)),
      api.on.downloadsUpdated((d) => {
        if (!downloadsBootstrappedRef.current) {
          seedDownloadNotificationSets(
            d,
            notifiedStartedIdsRef.current,
            notifiedTerminalIdsRef.current
          );
          downloadsBootstrappedRef.current = true;
          setDownloads(d);
          return;
        }
        const batch = collectDownloadNotifications(
          d,
          notifiedStartedIdsRef.current,
          notifiedTerminalIdsRef.current
        );
        if (batch.clearUnread) {
          setHasUnreadDownload(false);
        }
        if (batch.markUnread) {
          setHasUnreadDownload(true);
        }
        for (const ev of batch.events) {
          if (ev.type === 'started') {
            telemetryDispatch.showToast(
              translateCached(langRef.current, 'downloads.startedToast', {
                name: ev.item.filename,
              }),
              'info'
            );
          } else if (ev.type === 'completed') {
            telemetryDispatch.showToast(
              translateCached(langRef.current, 'downloads.completedToast', {
                name: ev.item.filename,
              }),
              'success'
            );
          } else if (ev.type === 'interrupted') {
            telemetryDispatch.showToast(
              translateCached(langRef.current, 'downloads.failedToast', {
                name: ev.item.filename,
              }),
              'error'
            );
          }
        }
        setDownloads(d);
      }),
      api.on.findInPageResult((r) => setFindResult(r)),
      api.on.translateState((payload) => {
        if (!payload?.tabId) return;
        setTranslateStates((prev) => ({ ...prev, [payload.tabId]: payload }));
      }),
    ];

    return () => {
      mounted = false;
      unsubs.forEach((u) => u());
    };
  }, [api, settingsDispatch, telemetryDispatch]);

  // Sync per-workspace theme, accent & atmospheric tint into SettingsProvider
  useEffect(() => {
    settingsDispatch.setWorkspaceThemeOverride(
      activeWorkspace?.themeOverride,
      activeWorkspace?.accentOverride,
      activeWorkspace?.color
    );
  }, [
    settingsDispatch,
    activeWorkspace?.themeOverride,
    activeWorkspace?.accentOverride,
    activeWorkspace?.color,
  ]);

  // Refresh site security info and vault autofill state when active tab ID or URL changes
  useEffect(() => {
    refreshSiteSecurity();
    const seq = ++autofillReqSeqRef.current;
    if (!activeTabIdForSec) {
      overlayDispatch.setAutofillState(null);
      return;
    }
    api.vault
      .getAutofillState(activeTabIdForSec)
      .then((st) => {
        if (autofillReqSeqRef.current === seq) {
          overlayDispatch.setAutofillState(st);
        }
      })
      .catch(() => {});
  }, [activeTabIdForSec, activeTabUrlForSec, refreshSiteSecurity, api, overlayDispatch]);

  const toggleReaderMode = useCallback(async () => {
    if (overlayDispatch.readerContentRef.current) {
      overlayDispatch.setReaderContent(null);
      return;
    }
    const currentTab = activeTabRef.current;
    if (!currentTab || currentTab.url.startsWith('aether://')) {
      telemetryDispatch.showToast(translateCached(langRef.current, 'reader.webOnly'));
      return;
    }
    try {
      const content = await api.tabs.getReaderContent(currentTab.id);
      if (content) {
        overlayDispatch.setReaderContent(content);
      } else {
        telemetryDispatch.showToast(translateCached(langRef.current, 'reader.extractFailed'));
      }
    } catch {
      telemetryDispatch.showToast(translateCached(langRef.current, 'reader.unavailable'));
    }
  }, [api, overlayDispatch, telemetryDispatch]);

  const openInternalPage = useCallback(
    async (page: string) => {
      try {
        const targetUrl = page.startsWith('aether://') ? page : `aether://${page}`;
        const existing = workspaceTabsRef.current.find((t) => t.url === targetUrl);
        if (existing) {
          await api.tabs.activate(existing.id);
        } else {
          await api.tabs.create({ url: targetUrl, activate: true });
        }
        overlayDispatch.setActivePopover('none');
        overlayDispatch.setCommandPaletteOpen(false);
      } catch (err) {
        console.warn('[useBrowserStore] Failed to open internal page:', page, err);
        telemetryDispatch.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
      }
    },
    [api, overlayDispatch, telemetryDispatch]
  );

  const closeTabsToRight = useCallback(
    async (tabId: string) => {
      try {
        return await api.tabs.closeToRight(tabId);
      } catch (err) {
        console.warn('[useBrowserStore] Failed to close tabs to right:', err);
        telemetryDispatch.showToast(translateCached(langRef.current, 'common.actionFailed'), 'error');
        return 0;
      }
    },
    [api, telemetryDispatch]
  );

  const downloadsValue = useMemo<DownloadsContextValue>(
    () => ({ downloads, hasUnreadDownload, clearUnreadDownload }),
    [downloads, hasUnreadDownload, clearUnreadDownload]
  );
  const windowStateValue = useMemo<WindowStateContextValue>(
    () => ({ windowState }),
    [windowState]
  );
  const siteSecurityValue = useMemo<SiteSecurityContextValue>(
    () => ({ activeSiteSecurity, refreshSiteSecurity }),
    [activeSiteSecurity, refreshSiteSecurity]
  );
  const bookmarksValue = useMemo<BookmarksContextValue>(
    () => ({ bookmarks, refreshBookmarks }),
    [bookmarks, refreshBookmarks]
  );
  const findResultValue = useMemo<FindResultContextValue>(() => ({ findResult }), [findResult]);
  const translateStatesValue = useMemo<TranslateStatesContextValue>(
    () => ({ translateStates }),
    [translateStates]
  );

  const coreValue = useMemo<TabsCoreContextValue>(
    () => ({
      ready,
      tabs,
      workspaceTabs,
      activeTabId,
      activeTab,
      tabGroups,
      workspaces,
      activeWorkspaceId,
      activeWorkspace,
      splitView,
      uncleanShutdown,
      dismissCrashBanner,
      openInternalPage,
      toggleReaderMode,
      closeTabsToRight,
    }),
    [
      ready,
      tabs,
      workspaceTabs,
      activeTabId,
      activeTab,
      tabGroups,
      workspaces,
      activeWorkspaceId,
      activeWorkspace,
      splitView,
      uncleanShutdown,
      dismissCrashBanner,
      openInternalPage,
      toggleReaderMode,
      closeTabsToRight,
    ]
  );

  return (
    <DownloadsContext.Provider value={downloadsValue}>
      <WindowStateContext.Provider value={windowStateValue}>
        <SiteSecurityContext.Provider value={siteSecurityValue}>
          <BookmarksContext.Provider value={bookmarksValue}>
            <FindResultContext.Provider value={findResultValue}>
              <TranslateStatesContext.Provider value={translateStatesValue}>
                <TabsCoreContext.Provider value={coreValue}>{children}</TabsCoreContext.Provider>
              </TranslateStatesContext.Provider>
            </FindResultContext.Provider>
          </BookmarksContext.Provider>
        </SiteSecurityContext.Provider>
      </WindowStateContext.Provider>
    </DownloadsContext.Provider>
  );
};

export const BrowserProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const api = useMemo(() => getAetherAPI(), []);
  const toastRef = useRef<(msg: string, tone?: ToastTone) => void>(() => {});
  const handleProviderError = useCallback((msg: string) => {
    toastRef.current(msg, 'error');
  }, []);

  return (
    <SettingsProvider api={api} onError={handleProviderError}>
      <TelemetryProvider api={api} toastRef={toastRef}>
        <OmniboxOverlayProvider>
          <OverlayProvider api={api}>
            <PermissionPromptProvider api={api}>
              <AppUpdateProvider api={api}>
                <TunnelProvider api={api}>
                  <TabsProvider api={api}>{children}</TabsProvider>
                </TunnelProvider>
              </AppUpdateProvider>
            </PermissionPromptProvider>
          </OverlayProvider>
        </OmniboxOverlayProvider>
      </TelemetryProvider>
    </SettingsProvider>
  );
};
