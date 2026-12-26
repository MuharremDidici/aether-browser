import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import {
  DEFAULT_SETTINGS,
  ECO_MODE_PRESETS,
  FEATURE_CAPABILITIES_BY_PRESET,
  normalizePersonaPreset,
} from '@shared/constants';
import type {
  BrowserSettings,
  PersonaPreset,
  SiteBoostConfig,
  TabGroupColor,
  ThemeMode,
} from '@shared/types';
import { normalizeBoostConfig } from '../../services/aetherClient';
import {
  VALID_THEMES,
  applyAetherModsToDocument,
  applyLocaleDirectionToDocument,
  applyThemeToDocument,
  getGroupColorHex,
  getSavedAccentId,
  getSavedCustomAccentHex,
  resolveThemePolarity,
  saveAccentId,
  saveCustomAccentHex,
  shouldReduceMotionForEco,
} from '../../utils/theme';
import { normalizeLang, translateCached } from '../../i18n/localeCache';
import { logIgnoredError } from '../../utils/logIgnoredError';
import type { LanguageCode } from '../../i18n/types';
import {
  BoostsContext,
  SettingsCoreContext,
  SettingsDispatchContext,
  resolveEffectiveThemeAndAccent,
  useApi,
} from '../contexts';
import type {
  BoostsContextValue,
  SettingsCoreContextValue,
  SettingsInternalDispatch,
} from '../types';

interface ErrorNotifierProps {
  onError?: (msg: string) => void;
}

function getSavedGlobalTheme(): ThemeMode | null {
  try {
    if (typeof localStorage === 'undefined') return null;
    const stored = localStorage.getItem('aether.theme');
    return stored && VALID_THEMES.has(stored as ThemeMode) ? (stored as ThemeMode) : null;
  } catch (err) {
    logIgnoredError('SettingsProvider.readSavedTheme', err);
    return null;
  }
}

function getSavedLangSafe(): string | null {
  try {
    return typeof localStorage !== 'undefined' ? localStorage.getItem('aether.language') : null;
  } catch (err) {
    logIgnoredError('SettingsProvider.readSavedLang', err);
    return null;
  }
}

export function normalizeShellSettings(raw: BrowserSettings): BrowserSettings {
  if (raw.tabLayout === 'horizontal' && raw.chromeStyle === 'spatial') {
    return { ...raw, chromeStyle: 'island' };
  }
  return raw;
}

export const SettingsProvider: React.FC<
  { api?: AetherAPI; children: React.ReactNode } & ErrorNotifierProps
> = ({ api: apiProp, onError, children }) => {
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
  const accentIdRef = useRef<string>(accentId);
  const customAccentHexRef = useRef<string>(customAccentHex);
  const accentSeqRef = useRef(0);
  const customAccentSeqRef = useRef(0);
  const [boosts, setBoosts] = useState<Record<string, SiteBoostConfig>>({});
  const boostsRef = useRef<Record<string, SiteBoostConfig>>(boosts);
  const boostsEpochRef = useRef(0);
  const MAX_BOOST_ORIGIN_SEQ_ENTRIES = 256;
  const boostOriginSeqRef = useRef<Map<string, number>>(new Map());
  const settingsPushedSeqRef = useRef(0);
  const personaSeqRef = useRef(0);
  const lastAppliedThemeSigRef = useRef<string>('');
  const [workspaceThemeOverride, setWorkspaceThemeOverrideState] = useState<{
    themeOverride?: ThemeMode | '';
    accentOverride?: string;
    workspaceColor?: TabGroupColor;
  }>({});
  const [privateModeOverride, setPrivateModeOverrideState] = useState(false);
  const [scheduleTick, setScheduleTick] = useState(0);
  const [themeRefreshTick, setThemeRefreshTick] = useState(0);
  const langRef = useRef<LanguageCode>(normalizeLang(getSavedLangSafe() ?? settings.language));
  const onErrorRef = useRef(onError);

  useLayoutEffect(() => {
    settingsRef.current = settings;
    accentIdRef.current = accentId;
    customAccentHexRef.current = customAccentHex;
    boostsRef.current = boosts;
    onErrorRef.current = onError;
  }, [settings, accentId, customAccentHex, boosts, onError]);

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
      const reqSeq = ++personaSeqRef.current;
      const startSettingsSeq = settingsPushedSeqRef.current;
      const nextChromeStyle = caps.chromeStyle ?? prev.chromeStyle ?? 'island';
      const nextTabLayout = nextChromeStyle === 'spatial' ? 'vertical' : 'horizontal';
      const patch: Partial<BrowserSettings> = {
        personaPreset: preset,
        aiPosture: caps.aiPosture,
        chromeStyle: nextChromeStyle,
        tabLayout: nextTabLayout,
        featureCapabilitiesOverride: null,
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
      let settingsUpdated = false;
      let updatedSettings: BrowserSettings | null = null;
      let postUpdateSeq = startSettingsSeq;
      const matchesPersonaPatch = (candidate: BrowserSettings): boolean =>
        candidate.personaPreset === patch.personaPreset &&
        candidate.aiPosture === patch.aiPosture &&
        candidate.chromeStyle === patch.chromeStyle &&
        candidate.tabLayout === patch.tabLayout;
      try {
        const updated = await api.settings.update(patch);
        settingsUpdated = true;
        updatedSettings = normalizeShellSettings(updated);
        if (settingsPushedSeqRef.current === startSettingsSeq && personaSeqRef.current === reqSeq) {
          setSettings(updatedSettings);
        }
        postUpdateSeq = settingsPushedSeqRef.current;
        if (api.pilot?.setPosture) {
          await api.pilot.setPosture(caps.aiPosture);
        }
      } catch (err) {
        console.warn('[useBrowserStore] Failed to apply persona preset:', err);
        const noExternalUpdateDuringPosture = settingsPushedSeqRef.current === postUpdateSeq;
        const noExternalUpdateDuringPatch =
          postUpdateSeq === startSettingsSeq || matchesPersonaPatch(settingsRef.current);
        if (settingsUpdated) {
          if (
            noExternalUpdateDuringPosture &&
            noExternalUpdateDuringPatch &&
            personaSeqRef.current === reqSeq
          ) {
            const rollbackPatch: Partial<BrowserSettings> = {
              personaPreset: prev.personaPreset,
              aiPosture: prev.aiPosture,
              chromeStyle: prev.chromeStyle,
              tabLayout: prev.tabLayout,
              featureCapabilitiesOverride: prev.featureCapabilitiesOverride ?? null,
              ...(preset === 'gamer' ? { eco: prev.eco } : {}),
              ...(preset === 'privacy' ? { shield: prev.shield } : {}),
            };
            const preRollbackSeq = settingsPushedSeqRef.current;
            try {
              const reverted = await api.settings.update(rollbackPatch);
              if (
                settingsPushedSeqRef.current === preRollbackSeq &&
                personaSeqRef.current === reqSeq
              ) {
                setSettings(normalizeShellSettings(reverted));
              }
            } catch (rollbackErr) {
              logIgnoredError('SettingsProvider.rollbackPersona', rollbackErr);
              if (
                updatedSettings &&
                settingsPushedSeqRef.current === preRollbackSeq &&
                personaSeqRef.current === reqSeq
              ) {
                setSettings(updatedSettings);
              }
            }
          }
        } else if (
          settingsPushedSeqRef.current === startSettingsSeq &&
          personaSeqRef.current === reqSeq
        ) {
          setSettings(prev);
        }
        onErrorRef.current?.(translateCached(langRef.current, 'common.actionFailed'));
      }
    },
    [api]
  );

  useEffect(() => {
    const unsubs = [
      api.on.settingsUpdated((rawNext) => {
        const next = normalizeShellSettings(rawNext);
        settingsPushedSeqRef.current += 1;
        langRef.current = normalizeLang(next.language);
        setSettingsHydrated(true);
        setSettings(next);
        syncAccentFromSettings(next);
      }),
      ...(api.on.chromeThemeChanged
        ? [
            api.on.chromeThemeChanged(() => {
              lastAppliedThemeSigRef.current = '';
              setThemeRefreshTick((n) => n + 1);
            }),
          ]
        : []),
    ];
    return () => unsubs.forEach((u) => u());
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
    micaBackdrop: settingMicaBackdrop,
    studioPalette: settingStudioPalette,
    aetherMods: settingAetherMods,
    safeMode: settingSafeMode,
    language: settingLanguage,
  } = settings;
  const settingEcoMode = settings.eco.mode;
  const settingEcoReduceMotion = Boolean(settings.eco.reduceMotion);

  useEffect(() => {
    if (typeof document === 'undefined' || !settingsHydrated) return;
    void scheduleTick;
    void themeRefreshTick;
    const ecoReduced = shouldReduceMotionForEco(
      settingEcoMode,
      undefined,
      settingEcoReduceMotion
    );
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

    const effectiveDarkPolarity =
      privateModeOverride || resolveThemePolarity(effectiveTheme) === 'dark';
    const workspaceTintHex =
      !workspaceThemeOverride.accentOverride?.trim() && workspaceThemeOverride.workspaceColor
        ? getGroupColorHex(workspaceThemeOverride.workspaceColor, effectiveDarkPolarity)
        : undefined;

    const themeSig = JSON.stringify([
      settingTheme,
      effectiveTheme,
      effectiveAccentId,
      effectiveCustomHex,
      ecoReduced,
      highContrast,
      Boolean(settingMicaBackdrop),
      workspaceTintHex ?? '',
      privateModeOverride,
      settingStudioPalette ?? null,
      settingAetherMods ?? null,
      Boolean(settingSafeMode),
      settingLanguage,
    ]);
    if (themeSig !== lastAppliedThemeSigRef.current) {
      lastAppliedThemeSigRef.current = themeSig;
      applyThemeToDocument({
        theme: effectiveTheme,
        accentId: effectiveAccentId,
        ecoReducedMotion: ecoReduced,
        customAccentHex: effectiveCustomHex,
        highContrast,
        workspaceTintHex,
        isPrivateMode: privateModeOverride,
        micaBackdrop: Boolean(settingMicaBackdrop),
        studioPalette: settingStudioPalette,
      });
      applyAetherModsToDocument(settingAetherMods, Boolean(settingSafeMode));
      applyLocaleDirectionToDocument(settingLanguage);

      try {
        if (typeof localStorage !== 'undefined') {
          localStorage.setItem('aether.theme', settingTheme);
          localStorage.setItem('aether.highContrast', String(highContrast));
          localStorage.setItem('aether.micaBackdrop', String(Boolean(settingMicaBackdrop)));
          if (settingStudioPalette) {
            localStorage.setItem('aether.studioPalette', JSON.stringify(settingStudioPalette));
          } else {
            localStorage.removeItem('aether.studioPalette');
          }
        }
      } catch (err) {
        logIgnoredError('SettingsProvider.persistThemePrefs', err);
      }
    }

    const cleanups: Array<() => void> = [];
    if (typeof window !== 'undefined' && typeof window.matchMedia === 'function') {
      const reducedMotionMql = window.matchMedia('(prefers-reduced-motion: reduce)');
      const onReducedMotionChange = (ev: MediaQueryListEvent) => {
        const nextEcoReduced = shouldReduceMotionForEco(
          settingEcoMode,
          Boolean(ev.matches),
          settingEcoReduceMotion
        );
        applyThemeToDocument({
          theme: effectiveTheme,
          accentId: effectiveAccentId,
          ecoReducedMotion: nextEcoReduced,
          customAccentHex: effectiveCustomHex,
          highContrast,
          workspaceTintHex,
          isPrivateMode: privateModeOverride,
          micaBackdrop: Boolean(settingMicaBackdrop),
          studioPalette: settingStudioPalette,
        });
      };
      if (typeof reducedMotionMql.addEventListener === 'function') {
        reducedMotionMql.addEventListener('change', onReducedMotionChange);
        cleanups.push(() => reducedMotionMql.removeEventListener('change', onReducedMotionChange));
      } else if (typeof reducedMotionMql.addListener === 'function') {
        reducedMotionMql.addListener(onReducedMotionChange);
        cleanups.push(() => reducedMotionMql.removeListener?.(onReducedMotionChange));
      }

      if (effectiveTheme === 'system') {
        const mql = window.matchMedia('(prefers-color-scheme: dark)');
        const onSystemThemeChange = () => {
          applyThemeToDocument({
            theme: 'system',
            accentId: effectiveAccentId,
            ecoReducedMotion: shouldReduceMotionForEco(
              settingEcoMode,
              Boolean(reducedMotionMql.matches),
              settingEcoReduceMotion
            ),
            customAccentHex: effectiveCustomHex,
            highContrast,
            workspaceTintHex,
            isPrivateMode: privateModeOverride,
            micaBackdrop: Boolean(settingMicaBackdrop),
            studioPalette: settingStudioPalette,
          });
        };
        if (typeof mql.addEventListener === 'function') {
          mql.addEventListener('change', onSystemThemeChange);
          cleanups.push(() => mql.removeEventListener('change', onSystemThemeChange));
        } else if (typeof mql.addListener === 'function') {
          mql.addListener(onSystemThemeChange);
          cleanups.push(() => mql.removeListener?.(onSystemThemeChange));
        }
      }
    }

    return () => {
      for (const fn of cleanups) fn();
    };
  }, [
    settingsHydrated,
    settingTheme,
    settingScheduleEnabled,
    settingLightStart,
    settingDarkStart,
    settingLightTheme,
    settingDarkTheme,
    settingHighContrast,
    settingMicaBackdrop,
    settingEcoMode,
    settingEcoReduceMotion,
    accentId,
    customAccentHex,
    workspaceThemeOverride,
    privateModeOverride,
    scheduleTick,
    themeRefreshTick,
    settingStudioPalette,
    settingAetherMods,
    settingSafeMode,
    settingLanguage,
  ]);

  const updateSiteBoost = useCallback(
    async (origin: string, config: SiteBoostConfig, _tabId?: string | null) => {
      // `_tabId` is accepted for BoostsContextValue parity; native `boosts:save` applies CSS across origin tabs.
      boostsEpochRef.current += 1;
      const originSeq = (boostOriginSeqRef.current.get(origin) ?? 0) + 1;
      boostOriginSeqRef.current.delete(origin);
      boostOriginSeqRef.current.set(origin, originSeq);
      if (boostOriginSeqRef.current.size > MAX_BOOST_ORIGIN_SEQ_ENTRIES) {
        const oldestOrigin = boostOriginSeqRef.current.keys().next().value;
        if (oldestOrigin !== undefined) boostOriginSeqRef.current.delete(oldestOrigin);
      }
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
      boostOriginSeqRef.current.delete(origin);
      boostOriginSeqRef.current.set(origin, originSeq);
      if (boostOriginSeqRef.current.size > MAX_BOOST_ORIGIN_SEQ_ENTRIES) {
        const oldestOrigin = boostOriginSeqRef.current.keys().next().value;
        if (oldestOrigin !== undefined) boostOriginSeqRef.current.delete(oldestOrigin);
      }
      const hadPrev = Object.prototype.hasOwnProperty.call(boostsRef.current, origin);
      const prevEntry = boostsRef.current[origin];
      setBoosts((prev) => {
        const next = { ...prev };
        delete next[origin];
        boostsRef.current = next;
        return next;
      });
      let deleted = false;
      try {
        await api.boosts.delete(origin);
        deleted = true;
        if (tabId) {
          await api.boosts.apply(tabId, '');
        }
      } catch (err) {
        let restored = !deleted;
        if (deleted && hadPrev && prevEntry && boostOriginSeqRef.current.get(origin) === originSeq) {
          try {
            await api.boosts.save(origin, prevEntry);
            restored = true;
          } catch (rollbackErr) {
            console.warn('[useBrowserStore] Failed to roll back deleted site boost:', rollbackErr);
          }
        }
        if (restored && boostOriginSeqRef.current.get(origin) === originSeq && hadPrev && prevEntry) {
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
