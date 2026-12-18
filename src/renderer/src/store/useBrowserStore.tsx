import React, { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import {
  DEFAULT_SETTINGS,
  DEFAULT_WORKSPACES,
  ECO_MODE_PRESETS,
  FEATURE_CAPABILITIES_BY_PRESET,
  detectBrowserLanguage,
  normalizePersonaPreset,
} from '@shared/constants';
import type {
  Bookmark,
  BrowserSettings,
  DownloadItem,
  FindInPageResult,
  PersonaPreset,
  SiteBoostConfig,
  SplitViewState,
  SystemMetrics,
  Tab,
  TabFolder,
  TabGroup,
  TabGroupColor,
  ThemeMode,
  TranslateStatePayload,
  WindowState,
  Workspace,
} from '@shared/types';
import type { BlockedRequestEvent, ShieldStats, SiteSecurityInfo } from '@shared/security-types';
import { getAetherAPI, normalizeBoostConfig } from '../services/aetherClient';
import {
  getEssentialsTabs,
  getTodayTabs,
  getVisibleTabStripTabs,
  getWorkspacePinnedTabs,
  pruneClosedIslandDomains,
} from './tabIslands';
import {
  collectDownloadNotifications,
  seedDownloadNotificationSets,
} from '../utils/downloads';
import { isInternalUrl } from '../utils/format';
import {
  VALID_THEMES,
  applyAetherModsToDocument,
  applyLocaleDirectionToDocument,
  applyThemeToDocument,
  getGroupColorHex,
  getSavedAccentId,
  getSavedCustomAccentHex,
  saveAccentId,
  saveCustomAccentHex,
  shouldReduceMotionForEco,
} from '../utils/theme';
import { consumeInitialSnapshot } from './bootSnapshot';
import { normalizeLang, translateCached } from '../i18n/localeCache';
import type { LanguageCode } from '../i18n/types';
import {
  AppUpdateProvider,
  ExtensionsProvider,
  OmniboxOverlayProvider,
  OverlayProvider,
  PermissionPromptProvider,
  ProfilesProvider,
  SidebarAppProvider,
  TunnelProvider,
  VaultAutofillProvider,
} from './auxiliaryProviders';
import {
  ApiContext,
  BookmarksActionsContext,
  BookmarksContext,
  BoostsContext,
  DEFAULT_SHIELD_STATS,
  DownloadsContext,
  FindResultContext,
  FocusTimerContext,
  MetricsContext,
  OverlayDispatchContext,
  SettingsCoreContext,
  SettingsDispatchContext,
  ShieldStatsContext,
  SiteSecurityContext,
  StatusBarContext,
  TabMetricsContext,
  type TabMetricsMap,
  TabsCoreContext,
  TabsRefContext,
  TelemetryDispatchContext,
  ToastActionsContext,
  ToastListContext,
  TranslateStatesContext,
  WindowStateContext,
  resolveEffectiveThemeAndAccent,
  useApi,
} from './contexts';
import type {
  BookmarksActionsContextValue,
  BookmarksContextValue,
  BoostsContextValue,
  DownloadsContextValue,
  FindResultContextValue,
  FocusTimerContextValue,
  FocusTimerState,
  MetricsContextValue,
  SettingsCoreContextValue,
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
export * from './CapabilityGate';
export {
  buildTabFolderTree,
  filterUnifiedTabStrip,
  getDescendantFolderIds,
  getEssentialsTabs,
  getTabsInFolder,
  getTodayTabs,
  getVisibleTabStripTabs,
  getWorkspacePinnedTabs,
  type TabFolderTreeNode,
} from './tabIslands';

// ---------------------------------------------------------------------------
// Core Providers (Settings, Telemetry, Tabs)
// ---------------------------------------------------------------------------

interface ErrorNotifierProps {
  onError?: (msg: string) => void;
}

const POMODORO_COUNT_KEY = 'aether.focusTimer.completedCount';
const CHIME_ENABLED_KEY = 'aether.focusTimer.chimeEnabled';

function playFocusChime(): void {
  try {
    if (typeof window === 'undefined') return;
    const AudioCtx =
      window.AudioContext ||
      (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!AudioCtx) return;
    const ctx = new AudioCtx();
    const now = ctx.currentTime;
    const playTone = (freq: number, startOffset: number, duration: number) => {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = 'sine';
      osc.frequency.setValueAtTime(freq, now + startOffset);
      gain.gain.setValueAtTime(0.001, now + startOffset);
      gain.gain.exponentialRampToValueAtTime(0.12, now + startOffset + 0.03);
      gain.gain.exponentialRampToValueAtTime(0.0001, now + startOffset + duration);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(now + startOffset);
      osc.stop(now + startOffset + duration + 0.02);
    };
    playTone(587.33, 0, 0.28);
    playTone(880.0, 0.16, 0.42);
    window.setTimeout(() => {
      void ctx.close().catch(() => {});
    }, 900);
  } catch {
    // Ignore audio context restriction errors
  }
}

function getSavedGlobalTheme(): ThemeMode | null {
  try {
    if (typeof localStorage === 'undefined') return null;
    const stored = localStorage.getItem('aether.theme');
    return stored && VALID_THEMES.has(stored as ThemeMode) ? (stored as ThemeMode) : null;
  } catch {
    return null;
  }
}

function getSavedLangSafe(): string | null {
  try {
    return typeof localStorage !== 'undefined' ? localStorage.getItem('aether.language') : null;
  } catch {
    return null;
  }
}

export function normalizeShellSettings(raw: BrowserSettings): BrowserSettings {
  if (raw.tabLayout === 'horizontal' && raw.chromeStyle === 'spatial') {
    return { ...raw, chromeStyle: 'island' };
  }
  return raw;
}

const SettingsProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode } & ErrorNotifierProps> = ({
  api: apiProp,
  onError,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const [settings, setSettings] = useState<BrowserSettings>(() => {
    const savedTheme = getSavedGlobalTheme();
    return normalizeShellSettings(
      savedTheme ? { ...DEFAULT_SETTINGS, theme: savedTheme } : DEFAULT_SETTINGS
    );
  });
  const [settingsHydrated, setSettingsHydrated] = useState(false);
  const [accentId, setAccentIdState] = useState<string>(() => getSavedAccentId());
  const [customAccentHex, setCustomAccentHexState] = useState<string>(() =>
    getSavedCustomAccentHex()
  );
  const settingsRef = useRef<BrowserSettings>(settings);
  settingsRef.current = settings;
  const accentIdRef = useRef<string>(accentId);
  accentIdRef.current = accentId;
  const customAccentHexRef = useRef<string>(customAccentHex);
  customAccentHexRef.current = customAccentHex;
  const accentSeqRef = useRef(0);
  const customAccentSeqRef = useRef(0);
  const [boosts, setBoosts] = useState<Record<string, SiteBoostConfig>>({});
  const boostsRef = useRef<Record<string, SiteBoostConfig>>(boosts);
  boostsRef.current = boosts;
  const boostsEpochRef = useRef(0);
  const boostOriginSeqRef = useRef<Map<string, number>>(new Map());
  const settingsPushedSeqRef = useRef(0);
  const [workspaceThemeOverride, setWorkspaceThemeOverrideState] = useState<{
    themeOverride?: ThemeMode | '';
    accentOverride?: string;
    workspaceColor?: TabGroupColor;
  }>({});
  const [privateModeOverride, setPrivateModeOverrideState] = useState(false);
  const [scheduleTick, setScheduleTick] = useState(0);
  const langRef = useRef<LanguageCode>(normalizeLang(getSavedLangSafe() ?? settings.language));
  const onErrorRef = useRef(onError);
  onErrorRef.current = onError;

  const markSettingsHydrated = useCallback(() => {
    setSettingsHydrated(true);
  }, []);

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

  const setPrivateModeOverride = useCallback((isPrivate: boolean) => {
    setPrivateModeOverrideState((prev) => (prev === isPrivate ? prev : isPrivate));
  }, []);

  const syncAccentFromSettings = useCallback((next: BrowserSettings) => {
    if (next.accentId) {
      accentSeqRef.current += 1;
      if (next.accentId !== accentIdRef.current) {
        accentIdRef.current = next.accentId;
        setAccentIdState(next.accentId);
        saveAccentId(next.accentId);
      }
    }
    if (typeof next.customAccentHex === 'string') {
      customAccentSeqRef.current += 1;
      if (next.customAccentHex !== customAccentHexRef.current) {
        customAccentHexRef.current = next.customAccentHex;
        setCustomAccentHexState(next.customAccentHex);
        saveCustomAccentHex(next.customAccentHex);
      }
    }
  }, []);

  const setAccentId = useCallback(
    (id: string) => {
      const seq = ++accentSeqRef.current;
      const prevAccentId = accentIdRef.current;
      const prevSettingsAccentId = settingsRef.current.accentId;
      accentIdRef.current = id;
      setAccentIdState(id);
      saveAccentId(id);
      setSettings((prev) => ({ ...prev, accentId: id }));
      api.settings.update({ accentId: id }).catch((err) => {
        console.warn('[useBrowserStore] Failed to update accentId:', err);
        if (accentSeqRef.current !== seq) return;
        accentIdRef.current = prevAccentId;
        setAccentIdState(prevAccentId);
        saveAccentId(prevAccentId);
        setSettings((prev) => ({ ...prev, accentId: prevSettingsAccentId }));
        onErrorRef.current?.(translateCached(langRef.current, 'common.actionFailed'));
      });
    },
    [api]
  );

  const setCustomAccentHex = useCallback(
    (hex: string) => {
      const seq = ++customAccentSeqRef.current;
      const prevCustomAccentHex = customAccentHexRef.current;
      const prevSettingsCustomAccentHex = settingsRef.current.customAccentHex;
      customAccentHexRef.current = hex;
      setCustomAccentHexState(hex);
      saveCustomAccentHex(hex);
      setSettings((prev) => ({ ...prev, customAccentHex: hex }));
      api.settings.update({ customAccentHex: hex }).catch((err) => {
        console.warn('[useBrowserStore] Failed to update customAccentHex:', err);
        if (customAccentSeqRef.current !== seq) return;
        customAccentHexRef.current = prevCustomAccentHex;
        setCustomAccentHexState(prevCustomAccentHex);
        saveCustomAccentHex(prevCustomAccentHex);
        setSettings((prev) => ({ ...prev, customAccentHex: prevSettingsCustomAccentHex }));
        onErrorRef.current?.(translateCached(langRef.current, 'common.actionFailed'));
      });
    },
    [api]
  );

  const applyPersonaPreset = useCallback(
    async (rawPreset: PersonaPreset) => {
      const preset = normalizePersonaPreset(rawPreset);
      const caps = FEATURE_CAPABILITIES_BY_PRESET[preset];
      const prev = settingsRef.current;
      const nextChromeStyle = caps.chromeStyle ?? prev.chromeStyle ?? 'island';
      const nextTabLayout = nextChromeStyle === 'spatial' ? 'vertical' : 'horizontal';
      const patch: Partial<BrowserSettings> = {
        personaPreset: preset,
        aiPosture: caps.aiPosture,
        chromeStyle: nextChromeStyle,
        tabLayout: nextTabLayout,
        featureCapabilitiesOverride: undefined,
        ...(preset === 'gamer' ? { eco: { ...ECO_MODE_PRESETS.eco } } : {}),
        ...(preset === 'privacy'
          ? {
              shield: {
                ...prev.shield,
                blockAds: true,
                blockTrackers: true,
                blockCryptominers: true,
                blockMalware: true,
                antiFingerprint: true,
                strictTrackingPrevention: true,
              },
            }
          : {}),
      };
      setSettings((curr) => normalizeShellSettings({ ...curr, ...patch }));
      try {
        const updated = await api.settings.update(patch);
        setSettings(normalizeShellSettings(updated));
        await api.pilot?.setPosture(caps.aiPosture);
      } catch (err) {
        console.warn('[useBrowserStore] Failed to apply persona preset:', err);
        setSettings(prev);
        onErrorRef.current?.(translateCached(langRef.current, 'common.actionFailed'));
      }
    },
    [api]
  );

  useEffect(() => {
    return api.on.settingsUpdated((rawNext) => {
      const next = normalizeShellSettings(rawNext);
      settingsPushedSeqRef.current += 1;
      langRef.current = normalizeLang(next.language);
      setSettingsHydrated(true);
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

  const {
    theme: settingTheme,
    themeScheduleEnabled: settingScheduleEnabled,
    themeScheduleLightStart: settingLightStart,
    themeScheduleDarkStart: settingDarkStart,
    themeScheduleLightTheme: settingLightTheme,
    themeScheduleDarkTheme: settingDarkTheme,
    highContrast: settingHighContrast,
  } = settings;
  const settingEcoMode = settings.eco.mode;

  useEffect(() => {
    if (typeof document === 'undefined' || !settingsHydrated) return;
    void scheduleTick;
    const ecoReduced = shouldReduceMotionForEco(settingEcoMode);
    const highContrast = Boolean(settingHighContrast);
    const { effectiveTheme, effectiveAccentId, effectiveCustomHex } =
      resolveEffectiveThemeAndAccent(
        {
          theme: settingTheme,
          themeScheduleEnabled: settingScheduleEnabled,
          themeScheduleLightStart: settingLightStart,
          themeScheduleDarkStart: settingDarkStart,
          themeScheduleLightTheme: settingLightTheme,
          themeScheduleDarkTheme: settingDarkTheme,
        },
        accentId,
        customAccentHex,
        workspaceThemeOverride
      );

    const workspaceTintHex =
      !workspaceThemeOverride.accentOverride?.trim() && workspaceThemeOverride.workspaceColor
        ? getGroupColorHex(workspaceThemeOverride.workspaceColor)
        : undefined;

    applyThemeToDocument(
      effectiveTheme,
      effectiveAccentId,
      ecoReduced,
      effectiveCustomHex,
      highContrast,
      workspaceTintHex,
      privateModeOverride,
      undefined,
      settings.studioPalette
    );
    applyAetherModsToDocument(settings.aetherMods, Boolean(settings.safeMode));
    applyLocaleDirectionToDocument(settings.language);

    try {
      if (typeof localStorage !== 'undefined') {
        localStorage.setItem('aether.theme', settingTheme);
        localStorage.setItem('aether.highContrast', String(highContrast));
        localStorage.setItem('aether.micaBackdrop', String(Boolean(settings.micaBackdrop)));
      }
    } catch {
      // ignore storage errors
    }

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
        highContrast,
        workspaceTintHex,
        privateModeOverride,
        undefined,
        settings.studioPalette
      );
    };
    if (typeof mql.addEventListener === 'function') {
      mql.addEventListener('change', onSystemThemeChange);
      return () => mql.removeEventListener('change', onSystemThemeChange);
    }
    mql.addListener?.(onSystemThemeChange);
    return () => mql.removeListener?.(onSystemThemeChange);
  }, [
    settingsHydrated,
    settingTheme,
    settingScheduleEnabled,
    settingLightStart,
    settingDarkStart,
    settingLightTheme,
    settingDarkTheme,
    settingHighContrast,
    settingEcoMode,
    accentId,
    customAccentHex,
    workspaceThemeOverride,
    privateModeOverride,
    scheduleTick,
    settings.studioPalette,
    settings.aetherMods,
    settings.safeMode,
    settings.language,
  ]);

  const updateSiteBoost = useCallback(
    async (origin: string, config: SiteBoostConfig, _tabId?: string | null) => {
      boostsEpochRef.current += 1;
      const originSeq = (boostOriginSeqRef.current.get(origin) ?? 0) + 1;
      boostOriginSeqRef.current.set(origin, originSeq);
      const hadPrev = Object.prototype.hasOwnProperty.call(boostsRef.current, origin);
      const prevEntry = boostsRef.current[origin];
      const normalized = normalizeBoostConfig(origin, config);
      setBoosts((prev) => {
        const next = { ...prev, [origin]: normalized };
        boostsRef.current = next;
        return next;
      });
      try {
        await api.boosts.save(origin, normalized);
      } catch (err) {
        if (boostOriginSeqRef.current.get(origin) === originSeq) {
          setBoosts((prev) => {
            const rolledBack = { ...prev };
            if (hadPrev && prevEntry) {
              rolledBack[origin] = prevEntry;
            } else {
              delete rolledBack[origin];
            }
            boostsRef.current = rolledBack;
            return rolledBack;
          });
        }
        onErrorRef.current?.(translateCached(langRef.current, 'common.actionFailed'));
        throw err;
      }
    },
    [api]
  );

  const resetSiteBoost = useCallback(
    async (origin: string, tabId?: string | null) => {
      boostsEpochRef.current += 1;
      const originSeq = (boostOriginSeqRef.current.get(origin) ?? 0) + 1;
      boostOriginSeqRef.current.set(origin, originSeq);
      const hadPrev = Object.prototype.hasOwnProperty.call(boostsRef.current, origin);
      const prevEntry = boostsRef.current[origin];
      setBoosts((prev) => {
        const next = { ...prev };
        delete next[origin];
        boostsRef.current = next;
        return next;
      });
      try {
        await api.boosts.delete(origin);
        if (tabId) {
          await api.boosts.apply(tabId, '');
        }
      } catch (err) {
        if (boostOriginSeqRef.current.get(origin) === originSeq && hadPrev && prevEntry) {
          setBoosts((prev) => {
            const rolledBack = { ...prev, [origin]: prevEntry };
            boostsRef.current = rolledBack;
            return rolledBack;
          });
        }
        onErrorRef.current?.(translateCached(langRef.current, 'common.actionFailed'));
        throw err;
      }
    },
    [api]
  );

  const dispatch = useMemo<SettingsInternalDispatch>(
    () => ({
      setSettings,
      setBoosts,
      syncAccentFromSettings,
      setWorkspaceThemeOverride,
      setPrivateModeOverride,
      markSettingsHydrated,
      langRef,
      settingsPushedSeqRef,
      boostsEpochRef,
    }),
    [syncAccentFromSettings, setWorkspaceThemeOverride, setPrivateModeOverride, markSettingsHydrated]
  );

  const coreValue = useMemo<SettingsCoreContextValue>(
    () => ({
      settings,
      accentId,
      setAccentId,
      customAccentHex,
      setCustomAccentHex,
      hydrated: settingsHydrated,
      applyPersonaPreset,
    }),
    [
      settings,
      accentId,
      setAccentId,
      customAccentHex,
      setCustomAccentHex,
      settingsHydrated,
      applyPersonaPreset,
    ]
  );

  const boostsValue = useMemo<BoostsContextValue>(
    () => ({
      boosts,
      updateSiteBoost,
      resetSiteBoost,
    }),
    [boosts, updateSiteBoost, resetSiteBoost]
  );

  return (
    <SettingsDispatchContext.Provider value={dispatch}>
      <BoostsContext.Provider value={boostsValue}>
        <SettingsCoreContext.Provider value={coreValue}>{children}</SettingsCoreContext.Provider>
      </BoostsContext.Provider>
    </SettingsDispatchContext.Provider>
  );
};

const TelemetryProvider: React.FC<{
  api?: AetherAPI;
  toastRef?: React.MutableRefObject<(msg: string, tone?: ToastTone) => void>;
  children: React.ReactNode;
}> = ({ api: apiProp, toastRef, children }) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const settingsDispatch = useContext(SettingsDispatchContext);
  const fallbackLangRef = useRef<LanguageCode>(normalizeLang(detectBrowserLanguage()));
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
  const toastsRef = useRef<ToastItem[]>(toasts);
  toastsRef.current = toasts;
  const toastSeqRef = useRef(0);
  const toastTimersRef = useRef<Map<number, ReturnType<typeof setTimeout>>>(new Map());
  const shieldStatsPushedSeqRef = useRef(0);

  const dismissToast = useCallback((id: number) => {
    const timer = toastTimersRef.current.get(id);
    if (timer !== undefined) {
      clearTimeout(timer);
      toastTimersRef.current.delete(id);
    }
    setToasts((prev) => {
      const next = prev.filter((t) => t.id !== id);
      toastsRef.current = next;
      return next;
    });
  }, []);

  const showToast = useCallback((msg: string, tone: ToastTone = 'info') => {
    const current = toastsRef.current;
    if (current.some((item) => item.message === msg && item.tone === tone)) {
      return;
    }
    const overflowCount = Math.max(0, current.length - 2);
    for (let i = 0; i < overflowCount; i++) {
      const evicted = current[i];
      if (evicted) {
        const oldTimer = toastTimersRef.current.get(evicted.id);
        if (oldTimer !== undefined) {
          clearTimeout(oldTimer);
          toastTimersRef.current.delete(evicted.id);
        }
      }
    }
    const id = ++toastSeqRef.current;
    const nextToasts = [...current.slice(-2), { id, message: msg, tone }];
    toastsRef.current = nextToasts;
    setToasts(nextToasts);
    const timer = setTimeout(() => {
      toastTimersRef.current.delete(id);
      setToasts((prev) => {
        const next = prev.filter((t) => t.id !== id);
        toastsRef.current = next;
        return next;
      });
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
      api.on.metricsUpdated((m) => {
        setMetrics(m);
      }),
      api.on.shieldStatsUpdated((s) => {
        shieldStatsPushedSeqRef.current += 1;
        setShieldStats(s);
      }),
      api.on.shieldBlockedRequest((ev) => {
        setRecentBlocked((prev) => [ev, ...prev].slice(0, 20));
      }),
      api.on.statusBarText((payload) => setStatusBarText(payload?.text ?? '')),
    ];
    return () => unsubs.forEach((u) => u());
  }, [api]);

  // Focus timer tick (ONLY runs when active — 0% CPU when paused/idle)
  const wasFocusRunningRef = useRef(false);
  useEffect(() => {
    if (!focusTimer.running) return;
    const id = setInterval(() => {
      setFocusTimer((prev) => {
        if (!prev.running) return prev;
        if (prev.secondsLeft <= 1) {
          return { ...prev, running: false, secondsLeft: 0 };
        }
        return { ...prev, secondsLeft: prev.secondsLeft - 1 };
      });
    }, 1000);
    return () => clearInterval(id);
  }, [focusTimer.running]);

  useEffect(() => {
    if (wasFocusRunningRef.current && !focusTimer.running && focusTimer.secondsLeft === 0) {
      showToast(translateCached(langRef.current, 'timer.done'), 'success');
      let nextCount = 1;
      try {
        if (typeof localStorage !== 'undefined') {
          const raw = Number(localStorage.getItem(POMODORO_COUNT_KEY));
          const current = Number.isFinite(raw) && raw >= 0 ? Math.floor(raw) : 0;
          nextCount = current + 1;
          localStorage.setItem(POMODORO_COUNT_KEY, String(nextCount));
          if (localStorage.getItem(CHIME_ENABLED_KEY) !== 'false') {
            playFocusChime();
          }
        }
      } catch {
        // Ignore storage errors
      }
      if (typeof window !== 'undefined') {
        window.dispatchEvent(
          new CustomEvent('aether:focus-timer-completed', { detail: { count: nextCount } })
        );
      }
    }
    wasFocusRunningRef.current = focusTimer.running;
  }, [focusTimer.running, focusTimer.secondsLeft, showToast]);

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
    const safeMinutes = Number.isFinite(minutes) ? Math.max(1, Math.round(minutes)) : 1;
    setFocusTimer({ running: false, presetMinutes: safeMinutes, secondsLeft: safeMinutes * 60 });
  }, []);

  const dispatch = useMemo<TelemetryInternalDispatch>(
    () => ({
      setMetrics,
      setShieldStats,
      setStatusBarText,
      showToast,
      shieldStatsPushedSeqRef,
    }),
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

const TabsProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const settingsDispatch = useContext(SettingsDispatchContext)!;
  const telemetryDispatch = useContext(TelemetryDispatchContext)!;
  const overlayDispatch = useContext(OverlayDispatchContext)!;
  const langRef = settingsDispatch.langRef;

  const [ready, setReady] = useState(false);
  const [bootstrapError, setBootstrapError] = useState<string | null>(null);
  const [tabs, setTabs] = useState<Tab[]>([]);
  const [activeTabId, setActiveTabId] = useState<string | null>(null);
  const [tabGroups, setTabGroups] = useState<TabGroup[]>([]);
  const [tabFolders, setTabFolders] = useState<TabFolder[]>([]);
  const [workspaces, setWorkspaces] = useState<Workspace[]>(DEFAULT_WORKSPACES);
  const [activeWorkspaceId, setActiveWorkspaceId] = useState<string>(
    DEFAULT_WORKSPACES[0]?.id ?? 'ws-default'
  );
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
  const workspacesRef = useRef<Workspace[]>(workspaces);
  workspacesRef.current = workspaces;
  const activeWorkspaceIdRef = useRef<string>(activeWorkspaceId);
  activeWorkspaceIdRef.current = activeWorkspaceId;
  const activeTabIdRef = useRef<string | null>(activeTabId);
  activeTabIdRef.current = activeTabId;

  const syncWorkspaceAndPrivateTheme = useCallback(
    (
      nextTabs: Tab[],
      nextActiveTabId: string | null,
      nextWorkspaces: Workspace[],
      nextActiveWorkspaceId: string
    ) => {
      const ws = nextWorkspaces.find((w) => w.id === nextActiveWorkspaceId) ?? null;
      const tab =
        nextTabs.find(
          (t) => t.id === nextActiveTabId && t.workspaceId === nextActiveWorkspaceId
        ) ?? null;
      settingsDispatch.setWorkspaceThemeOverride(
        ws?.themeOverride,
        ws?.accentOverride,
        ws?.color
      );
      settingsDispatch.setPrivateModeOverride?.(Boolean(tab?.isPrivate || ws?.isPrivate));
    },
    [settingsDispatch]
  );

  const dismissCrashBanner = useCallback(() => setUncleanShutdown(false), []);
  const clearUnreadDownload = useCallback(() => setHasUnreadDownload(false), []);

  const refreshBookmarks = useCallback(async () => {
    const seq = ++bookmarksEpochRef.current;
    try {
      const list = await api.bookmarks.list();
      if (bookmarksEpochRef.current === seq) {
        setBookmarks(list);
      }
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

  const settingsCore = useContext(SettingsCoreContext);
  const tabStripScope: 'workspace' | 'unified' =
    settingsCore?.settings.tabStripScope === 'unified' ? 'unified' : 'workspace';

  const lockedWorkspaceIds = useMemo(
    () => workspaces.filter((w) => Boolean(w.lockedByBiometric)).map((w) => w.id),
    [workspaces]
  );

  const lockedWorkspaceIdSet = useMemo(
    () => new Set(lockedWorkspaceIds),
    [lockedWorkspaceIds]
  );

  const visibleTabs = useMemo(
    () =>
      getVisibleTabStripTabs(
        tabs,
        workspaces,
        activeWorkspaceId,
        tabStripScope,
        lockedWorkspaceIdSet
      ),
    [tabs, workspaces, activeWorkspaceId, tabStripScope, lockedWorkspaceIdSet]
  );

  const essentialsTabs = useMemo(
    () => getEssentialsTabs(tabs, workspaces, lockedWorkspaceIdSet),
    [tabs, workspaces, lockedWorkspaceIdSet]
  );

  const workspacePinnedTabs = useMemo(
    () => getWorkspacePinnedTabs(tabs, activeWorkspaceId),
    [tabs, activeWorkspaceId]
  );

  const todayTabs = useMemo(
    () => getTodayTabs(tabs, activeWorkspaceId),
    [tabs, activeWorkspaceId]
  );

  const activeTabRef = useRef(activeTab);
  activeTabRef.current = activeTab;
  const workspaceTabsRef = useRef(workspaceTabs);
  workspaceTabsRef.current = workspaceTabs;

  const activeTabIdForSec = activeTab?.id ?? null;
  const activeTabUrlForSec = activeTab?.url ?? null;
  const secReqSeqRef = useRef(0);
  const lastSecTargetRef = useRef<{ tabId: string | null; url: string | null }>({
    tabId: null,
    url: null,
  });
  const fallbackAutofillReqSeqRef = useRef(0);
  const autofillReqSeqRef = overlayDispatch.autofillReqSeqRef ?? fallbackAutofillReqSeqRef;
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
  const tabsEpochRef = useRef(0);
  const groupsEpochRef = useRef(0);
  const workspacesListEpochRef = useRef(0);
  const activeWorkspaceEpochRef = useRef(0);
  const splitViewEpochRef = useRef(0);
  const windowStateEpochRef = useRef(0);
  const downloadsEpochRef = useRef(0);
  const bookmarksEpochRef = useRef(0);
  const readerReqSeqRef = useRef(0);
  const [bootstrapAttempt, setBootstrapAttempt] = useState(0);

  const retryBootstrap = useCallback(() => {
    setBootstrapError(null);
    setBootstrapAttempt((n) => n + 1);
  }, []);

  const refreshSiteSecurity = useCallback(
    () =>
      executeSiteSecurityRefresh({
        tabId: activeTabIdForSec,
        url: activeTabUrlForSec,
        lastTargetRef: lastSecTargetRef,
        nextSeq: () => ++secReqSeqRef.current,
        getCurrentSeq: () => secReqSeqRef.current,
        isMounted: () => mountedRef.current,
        getSiteInfo: (url, tabId) => api.security.getSiteInfo(url, tabId),
        setSiteSecurity: setActiveSiteSecurity,
      }),
    [api, activeTabIdForSec, activeTabUrlForSec]
  );

  // Initial bootstrap & IPC subscriptions for core browser state
  useEffect(() => {
    let mounted = true;
    let retryTimer: ReturnType<typeof setTimeout> | null = null;

    async function fetchSnapshotWithRetry(): Promise<Awaited<ReturnType<typeof api.app.getSnapshot>>> {
      const delays = [200, 500];
      let lastErr: unknown = null;
      for (let attempt = 0; attempt <= delays.length; attempt++) {
        try {
          const prefetched = attempt === 0 ? consumeInitialSnapshot(api) : null;
          return await (prefetched ?? api.app.getSnapshot());
        } catch (err) {
          lastErr = err;
          if (!mounted || attempt >= delays.length) {
            throw err;
          }
          await new Promise<void>((resolve) => {
            retryTimer = setTimeout(() => {
              retryTimer = null;
              resolve();
            }, delays[attempt]);
          });
          if (!mounted) {
            throw err;
          }
        }
      }
      throw lastErr;
    }

    const settingsSeqRef = settingsDispatch.settingsPushedSeqRef;
    const shieldStatsSeqRef = telemetryDispatch.shieldStatsPushedSeqRef;

    async function bootstrap() {
      const startTabsEpoch = tabsEpochRef.current;
      const startGroupsEpoch = groupsEpochRef.current;
      const startWorkspacesListEpoch = workspacesListEpochRef.current;
      const startActiveWorkspaceEpoch = activeWorkspaceEpochRef.current;
      const startSplitEpoch = splitViewEpochRef.current;
      const startWindowEpoch = windowStateEpochRef.current;
      const startDownloadsEpoch = downloadsEpochRef.current;
      const startBookmarksEpoch = bookmarksEpochRef.current;
      const startSecSeq = secReqSeqRef.current;
      const startSettingsEpoch = settingsSeqRef?.current ?? 0;
      const startShieldEpoch = shieldStatsSeqRef?.current ?? 0;

      try {
        // Hydrate critical shell snapshot immediately; defer secondary collections (bookmarks/downloads/boosts) until after snapshot resolves.
        const snapshot = await fetchSnapshotWithRetry();
        if (!mounted) return;
        setBootstrapError(null);
        if (tabsEpochRef.current === startTabsEpoch) {
          tabsRef.current = snapshot.tabs;
          activeTabIdRef.current = snapshot.activeTabId;
          setTabs(snapshot.tabs);
          setActiveTabId(snapshot.activeTabId);
          setTranslateStates((prev) => {
            const keys = Object.keys(prev);
            if (keys.length === 0) return prev;
            const openIds = new Set(snapshot.tabs.map((t) => t.id));
            let changed = false;
            const next: Record<string, TranslateStatePayload> = {};
            for (const k of keys) {
              if (openIds.has(k)) {
                next[k] = prev[k]!;
              } else {
                changed = true;
              }
            }
            return changed ? next : prev;
          });
        }
        if (groupsEpochRef.current === startGroupsEpoch) {
          setTabGroups(snapshot.tabGroups);
        }
        if (snapshot.tabFolders) {
          setTabFolders(snapshot.tabFolders);
        }
        if (workspacesListEpochRef.current === startWorkspacesListEpoch) {
          workspacesRef.current = snapshot.workspaces;
          setWorkspaces(snapshot.workspaces);
        }
        if (activeWorkspaceEpochRef.current === startActiveWorkspaceEpoch) {
          activeWorkspaceIdRef.current = snapshot.activeWorkspaceId;
          setActiveWorkspaceId(snapshot.activeWorkspaceId);
        }
        syncWorkspaceAndPrivateTheme(
          tabsRef.current,
          activeTabIdRef.current,
          workspacesRef.current,
          activeWorkspaceIdRef.current
        );
        if (splitViewEpochRef.current === startSplitEpoch) {
          setSplitView(snapshot.splitView);
        }
        if (windowStateEpochRef.current === startWindowEpoch) {
          setWindowState(snapshot.windowState);
        }
        setUncleanShutdown(Boolean(snapshot.uncleanShutdown));
        const startBoostsEpoch = settingsDispatch.boostsEpochRef?.current ?? 0;
        if (snapshot.activeSiteSecurity && secReqSeqRef.current === startSecSeq) {
          const snapActiveTab = snapshot.tabs.find(
            (t) => t.id === snapshot.activeTabId && t.workspaceId === snapshot.activeWorkspaceId
          );
          lastSecTargetRef.current = {
            tabId: snapActiveTab?.id ?? snapshot.activeTabId ?? null,
            url: snapActiveTab?.url ?? snapshot.activeSiteSecurity.url ?? null,
          };
          setActiveSiteSecurity(snapshot.activeSiteSecurity);
        }
        if (!settingsSeqRef || settingsSeqRef.current === startSettingsEpoch) {
          const normalizedSettings = normalizeShellSettings(snapshot.settings);
          langRef.current = normalizeLang(normalizedSettings.language);
          settingsDispatch.markSettingsHydrated?.();
          settingsDispatch.setSettings(normalizedSettings);
          settingsDispatch.syncAccentFromSettings(normalizedSettings);
        }
        if (!shieldStatsSeqRef || shieldStatsSeqRef.current === startShieldEpoch) {
          telemetryDispatch.setShieldStats(snapshot.shieldStats);
        }
        api.bookmarks
          .list()
          .then((bms) => {
            if (mounted && bookmarksEpochRef.current === startBookmarksEpoch) {
              setBookmarks(bms);
            }
          })
          .catch((err) => {
            console.warn('[useBrowserStore] Failed to load bookmarks:', err);
          });
        api.downloads
          .list()
          .then((dls) => {
            if (mounted && downloadsEpochRef.current === startDownloadsEpoch) {
              if (!downloadsBootstrappedRef.current) {
                seedDownloadNotificationSets(
                  dls,
                  notifiedStartedIdsRef.current,
                  notifiedTerminalIdsRef.current
                );
                downloadsBootstrappedRef.current = true;
              }
              setDownloads(dls);
            }
          })
          .catch((err) => {
            console.warn('[useBrowserStore] Failed to load downloads:', err);
          });
        api.boosts
          .list()
          .then((b) => {
            if (
              mounted &&
              (!settingsDispatch.boostsEpochRef ||
                settingsDispatch.boostsEpochRef.current === startBoostsEpoch)
            ) {
              settingsDispatch.setBoosts(b);
            }
          })
          .catch((err) => {
            console.warn('[useBrowserStore] Failed to load site boosts:', err);
          });
      } catch (err) {
        console.warn('[useBrowserStore] Bootstrap failed:', err);
        if (mounted) {
          setBootstrapError(
            err instanceof Error && err.message.trim()
              ? err.message
              : translateCached(langRef.current, 'common.actionFailed')
          );
        }
      } finally {
        if (mounted) setReady(true);
      }
    }

    // Subscribe to push events BEFORE initiating async snapshot fetches so live updates are never lost
    const unsubs = [
      api.on.tabsUpdated((payload) => {
        tabsEpochRef.current += 1;
        tabsRef.current = payload.tabs;
        activeTabIdRef.current = payload.activeTabId;
        setTabs(payload.tabs);
        setActiveTabId(payload.activeTabId);
        if (payload.activeWorkspaceId) {
          activeWorkspaceEpochRef.current += 1;
          activeWorkspaceIdRef.current = payload.activeWorkspaceId;
          setActiveWorkspaceId(payload.activeWorkspaceId);
        }
        syncWorkspaceAndPrivateTheme(
          payload.tabs,
          payload.activeTabId,
          workspacesRef.current,
          activeWorkspaceIdRef.current
        );
        setTranslateStates((prev) => {
          const keys = Object.keys(prev);
          if (keys.length === 0) return prev;
          const openIds = new Set(payload.tabs.map((t) => t.id));
          let changed = false;
          const next: Record<string, TranslateStatePayload> = {};
          for (const k of keys) {
            if (openIds.has(k)) {
              next[k] = prev[k]!;
            } else {
              changed = true;
            }
          }
          return changed ? next : prev;
        });
      }),
      api.on.groupsUpdated((groups) => {
        groupsEpochRef.current += 1;
        setTabGroups(groups);
      }),
      api.on.workspacesUpdated((payload) => {
        workspacesListEpochRef.current += 1;
        activeWorkspaceEpochRef.current += 1;
        workspacesRef.current = payload.workspaces;
        activeWorkspaceIdRef.current = payload.activeWorkspaceId;
        setWorkspaces(payload.workspaces);
        setActiveWorkspaceId(payload.activeWorkspaceId);
        // Keep activeTabId consistent with the newly active workspace (null when empty)
        const currentTabs = tabsRef.current;
        const prevActiveId = activeTabIdRef.current;
        const prevStillInWs =
          prevActiveId &&
          currentTabs.some(
            (t) => t.id === prevActiveId && t.workspaceId === payload.activeWorkspaceId
          );
        const nextActiveId = prevStillInWs
          ? prevActiveId
          : (currentTabs.find((t) => t.workspaceId === payload.activeWorkspaceId)?.id ?? null);
        activeTabIdRef.current = nextActiveId;
        setActiveTabId(nextActiveId);
        syncWorkspaceAndPrivateTheme(
          currentTabs,
          nextActiveId,
          payload.workspaces,
          payload.activeWorkspaceId
        );
      }),
      api.on.splitViewUpdated((state) => {
        splitViewEpochRef.current += 1;
        setSplitView(state);
      }),
      api.on.windowStateUpdated((state) => {
        windowStateEpochRef.current += 1;
        setWindowState(state);
      }),
      api.on.downloadsUpdated((d) => {
        downloadsEpochRef.current += 1;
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
      ...(api.on.foldersUpdated
        ? [
            api.on.foldersUpdated((folders) => {
              setTabFolders(folders);
            }),
          ]
        : []),
    ];

    void bootstrap();

    return () => {
      mounted = false;
      if (retryTimer !== null) {
        clearTimeout(retryTimer);
        retryTimer = null;
      }
      unsubs.forEach((u) => u());
    };
  }, [api, settingsDispatch, telemetryDispatch, syncWorkspaceAndPrivateTheme, bootstrapAttempt]);

  // Clear stale hover status bar text when activeTabId changes or navigates to aether://
  useEffect(() => {
    telemetryDispatch.setStatusBarText('');
  }, [activeTabId, telemetryDispatch]);

  useEffect(() => {
    if (activeTabUrlForSec && isInternalUrl(activeTabUrlForSec)) {
      telemetryDispatch.setStatusBarText('');
    }
  }, [activeTabUrlForSec, telemetryDispatch]);

  // Refresh site security info, clear stale reader overlay, and update autofill state when active tab ID or URL changes
  useEffect(() => {
    let active = true;
    readerReqSeqRef.current += 1;
    if (overlayDispatch.readerContentRef.current) {
      overlayDispatch.setReaderContent(null);
    }
    void refreshSiteSecurity();
    const seq = ++autofillReqSeqRef.current;
    if (!activeTabIdForSec) {
      overlayDispatch.setAutofillState(null);
      return;
    }
    api.vault
      .getAutofillState(activeTabIdForSec)
      .then((st) => {
        if (active && autofillReqSeqRef.current === seq) {
          overlayDispatch.setAutofillState(st);
        }
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [
    activeTabIdForSec,
    activeTabUrlForSec,
    refreshSiteSecurity,
    api,
    overlayDispatch,
    autofillReqSeqRef,
  ]);

  useEffect(() => {
    pruneClosedIslandDomains(tabs);
  }, [tabs]);

  const toggleReaderMode = useCallback(async () => {
    if (overlayDispatch.readerContentRef.current) {
      readerReqSeqRef.current += 1;
      overlayDispatch.setReaderContent(null);
      return;
    }
    const currentTab = activeTabRef.current;
    if (!currentTab || currentTab.url.startsWith('aether://')) {
      telemetryDispatch.showToast(translateCached(langRef.current, 'reader.webOnly'));
      return;
    }
    const seq = ++readerReqSeqRef.current;
    const tabIdAtStart = currentTab.id;
    const urlAtStart = currentTab.url;
    try {
      const content = await api.tabs.getReaderContent(currentTab.id);
      if (
        !mountedRef.current ||
        readerReqSeqRef.current !== seq ||
        activeTabRef.current?.id !== tabIdAtStart ||
        activeTabRef.current?.url !== urlAtStart
      ) {
        return;
      }
      if (content) {
        overlayDispatch.setReaderContent(content);
      } else {
        telemetryDispatch.showToast(translateCached(langRef.current, 'reader.extractFailed'));
      }
    } catch {
      if (mountedRef.current && readerReqSeqRef.current === seq) {
        telemetryDispatch.showToast(translateCached(langRef.current, 'reader.unavailable'));
      }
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
  const bookmarksActionsValue = useMemo<BookmarksActionsContextValue>(
    () => ({ refreshBookmarks }),
    [refreshBookmarks]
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
      visibleTabs,
      essentialsTabs,
      workspacePinnedTabs,
      todayTabs,
      tabFolders,
      tabStripScope,
      lockedWorkspaceIds,
      activeTabId,
      activeTab,
      tabGroups,
      workspaces,
      activeWorkspaceId,
      activeWorkspace,
      splitView,
      uncleanShutdown,
      bootstrapError,
      retryBootstrap,
      dismissCrashBanner,
      openInternalPage,
      toggleReaderMode,
      closeTabsToRight,
    }),
    [
      ready,
      tabs,
      workspaceTabs,
      visibleTabs,
      essentialsTabs,
      workspacePinnedTabs,
      todayTabs,
      tabFolders,
      tabStripScope,
      lockedWorkspaceIds,
      activeTabId,
      activeTab,
      tabGroups,
      workspaces,
      activeWorkspaceId,
      activeWorkspace,
      splitView,
      uncleanShutdown,
      bootstrapError,
      retryBootstrap,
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
          <BookmarksActionsContext.Provider value={bookmarksActionsValue}>
            <BookmarksContext.Provider value={bookmarksValue}>
              <FindResultContext.Provider value={findResultValue}>
                <TranslateStatesContext.Provider value={translateStatesValue}>
                  <TabsRefContext.Provider value={tabsRef}>
                    <TabsCoreContext.Provider value={coreValue}>{children}</TabsCoreContext.Provider>
                  </TabsRefContext.Provider>
                </TranslateStatesContext.Provider>
              </FindResultContext.Provider>
            </BookmarksContext.Provider>
          </BookmarksActionsContext.Provider>
        </SiteSecurityContext.Provider>
      </WindowStateContext.Provider>
    </DownloadsContext.Provider>
  );
};

/**
 * Refreshes `SiteSecurityInfo` for the active tab/URL, clearing stale security state
 * immediately before IPC dispatch whenever the active tab or URL changes and never
 * retaining a previous tab's security state on lookup failure.
 */
export async function executeSiteSecurityRefresh(params: {
  tabId: string | null;
  url: string | null;
  lastTargetRef: { current: { tabId: string | null; url: string | null } };
  nextSeq: () => number;
  getCurrentSeq: () => number;
  isMounted: () => boolean;
  getSiteInfo: (url: string, tabId: string) => Promise<SiteSecurityInfo>;
  setSiteSecurity: React.Dispatch<React.SetStateAction<SiteSecurityInfo | null>>;
}): Promise<void> {
  const { tabId, url, lastTargetRef, nextSeq, getCurrentSeq, isMounted, getSiteInfo, setSiteSecurity } =
    params;
  const seq = nextSeq();
  const prev = lastTargetRef.current;
  const targetChanged = prev.tabId !== tabId || prev.url !== url;
  if (targetChanged) {
    lastTargetRef.current = { tabId, url };
    setSiteSecurity(null);
  }
  if (!tabId || !url) {
    setSiteSecurity(null);
    return;
  }
  try {
    const info = await getSiteInfo(url, tabId);
    if (isMounted() && getCurrentSeq() === seq) {
      setSiteSecurity(info);
    }
  } catch {
    if (isMounted() && getCurrentSeq() === seq) {
      if (targetChanged) {
        setSiteSecurity(null);
      } else {
        setSiteSecurity((prevSec) => (prevSec && prevSec.url === url ? prevSec : null));
      }
    }
  }
}

export function mergeTabMetricDeltas(prev: TabMetricsMap, rawDeltas: unknown): TabMetricsMap {
  if (!rawDeltas || typeof rawDeltas !== 'object' || Array.isArray(rawDeltas)) {
    return prev;
  }
  let next: TabMetricsMap | null = null;
  for (const [tabId, rawEntry] of Object.entries(rawDeltas as Record<string, unknown>)) {
    if (!tabId || !rawEntry || typeof rawEntry !== 'object' || Array.isArray(rawEntry)) {
      continue;
    }
    const entryObj = rawEntry as {
      memoryKb?: unknown;
      memoryKB?: unknown;
      cpuPercent?: unknown;
    };
    const prevEntry = prev[tabId];
    const memoryKb =
      typeof entryObj.memoryKb === 'number' && Number.isFinite(entryObj.memoryKb)
        ? entryObj.memoryKb
        : typeof entryObj.memoryKB === 'number' && Number.isFinite(entryObj.memoryKB)
          ? entryObj.memoryKB
          : (prevEntry?.memoryKb ?? 0);
    const cpuPercent =
      typeof entryObj.cpuPercent === 'number' && Number.isFinite(entryObj.cpuPercent)
        ? entryObj.cpuPercent
        : (prevEntry?.cpuPercent ?? 0);
    if (!prevEntry || prevEntry.memoryKb !== memoryKb || prevEntry.cpuPercent !== cpuPercent) {
      if (!next) next = { ...prev };
      next[tabId] = { memoryKb, cpuPercent };
    }
  }
  return next ?? prev;
}

const TabMetricsProvider: React.FC<{ api?: AetherAPI; children: React.ReactNode }> = ({
  api: apiProp,
  children,
}) => {
  const ctxApi = useApi();
  const api = apiProp ?? ctxApi;
  const [tabMetrics, setTabMetrics] = useState<TabMetricsMap>({});

  useEffect(() => {
    const applyDeltas = (deltas: unknown) => {
      setTabMetrics((prev) => mergeTabMetricDeltas(prev, deltas));
    };

    const unsubs: Array<() => void> = [];

    const onWithTabMetrics = api.on as unknown as {
      tabMetricsUpdated?: (cb: (payload: TabMetricsMap) => void) => () => void;
    };
    if (typeof onWithTabMetrics.tabMetricsUpdated === 'function') {
      unsubs.push(onWithTabMetrics.tabMetricsUpdated(applyDeltas));
    }

    unsubs.push(
      api.on.tabsUpdated((payload) => {
        setTabMetrics((prev) => {
          const keys = Object.keys(prev);
          if (keys.length === 0) return prev;
          const openIds = new Set(payload.tabs.map((t) => t.id));
          let changed = false;
          const next: TabMetricsMap = {};
          for (const k of keys) {
            if (openIds.has(k)) {
              next[k] = prev[k]!;
            } else {
              changed = true;
            }
          }
          return changed ? next : prev;
        });
      })
    );

    if (typeof window !== 'undefined') {
      const webview = (
        window as unknown as {
          chrome?: {
            webview?: {
              addEventListener?: (type: 'message', listener: (ev: { data: unknown }) => void) => void;
              removeEventListener?: (
                type: 'message',
                listener: (ev: { data: unknown }) => void
              ) => void;
            };
          };
        }
      ).chrome?.webview;

      if (webview && typeof webview.addEventListener === 'function') {
        const handleWebViewMessage = (event: { data: unknown }) => {
          let rawData: unknown = event?.data;
          if (typeof rawData === 'string') {
            try {
              rawData = JSON.parse(rawData);
            } catch {
              return;
            }
          }
          if (!rawData || typeof rawData !== 'object' || Array.isArray(rawData)) return;
          const envelope = rawData as { t?: unknown; ch?: unknown; p?: unknown };
          if (envelope.t === 'ev' && envelope.ch === 'event:tab-metrics-updated') {
            applyDeltas(envelope.p);
          }
        };
        webview.addEventListener('message', handleWebViewMessage);
        unsubs.push(() => webview.removeEventListener?.('message', handleWebViewMessage));
      }

      const handleCustomEvent = (event: Event) => {
        const custom = event as CustomEvent<unknown>;
        applyDeltas(custom.detail);
      };
      window.addEventListener('aether:tab-metrics-updated', handleCustomEvent);
      unsubs.push(() => window.removeEventListener('aether:tab-metrics-updated', handleCustomEvent));
    }

    return () => {
      unsubs.forEach((u) => u());
    };
  }, [api]);

  return <TabMetricsContext.Provider value={tabMetrics}>{children}</TabMetricsContext.Provider>;
};

export const BrowserProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const api = useMemo(() => getAetherAPI(), []);
  const toastRef = useRef<(msg: string, tone?: ToastTone) => void>(() => {});
  const handleProviderError = useCallback((msg: string) => {
    toastRef.current(msg, 'error');
  }, []);

  return (
    <ApiContext.Provider value={api}>
      <SettingsProvider onError={handleProviderError}>
        <TelemetryProvider toastRef={toastRef}>
          <OmniboxOverlayProvider>
            <OverlayProvider>
              <PermissionPromptProvider>
                <AppUpdateProvider>
                  <TunnelProvider>
                    <ExtensionsProvider>
                      <ProfilesProvider>
                        <SidebarAppProvider>
                          <VaultAutofillProvider>
                            <TabMetricsProvider>
                              <TabsProvider>{children}</TabsProvider>
                            </TabMetricsProvider>
                          </VaultAutofillProvider>
                        </SidebarAppProvider>
                      </ProfilesProvider>
                    </ExtensionsProvider>
                  </TunnelProvider>
                </AppUpdateProvider>
              </PermissionPromptProvider>
            </OverlayProvider>
          </OmniboxOverlayProvider>
        </TelemetryProvider>
      </SettingsProvider>
    </ApiContext.Provider>
  );
};
