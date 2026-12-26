import { useEffect, useRef, useState } from 'react';
import { DEFAULT_STUDIO_PALETTE } from '@shared/constants';
import type {
  AetherModManifest,
  BrowserSettings,
  NtpWidgetConfig,
  StudioPaletteConfig,
} from '@shared/types';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import { BACKDROP_KEY, loadBackdrop } from '../../pages/newtab/ntpTypes';
import {
  applyAetherModsToDocument,
  applySettingsTheme,
  computeStudioPaletteTokens,
  getEffectiveElevatedHex,
  getEffectiveSurfaceHex,
  getEffectiveTonalSurfaceHighestHex,
  getGroupColorHex,
  getSavedCustomAccentHex,
  isDarkTheme,
  normalizeHexColor,
  resolveActiveAccent,
  resolveScheduledTheme,
  resolveThemePolarity,
  saveAccentId,
  saveCustomAccentHex,
  shouldReduceMotionForEco,
} from '../../../utils/theme';
import {
  useActiveTabSummary,
  useApi,
  useSettingsCore,
  useToast,
  useWorkspaceSummary,
} from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { getLocalizedWorkspaceName } from '../../TabItem';

export function useThemeAppearanceController(
  ntpWidgets: NtpWidgetConfig,
  onSettingSaved?: () => void
) {
  const api = useApi();
  const { settings, accentId, setAccentId, setCustomAccentHex } = useSettingsCore();
  const activeTab = useActiveTabSummary();
  const { activeWorkspace } = useWorkspaceSummary();
  const { showToast } = useToast();
  const { t, lang, setLang, languages } = useI18n();

  const effectiveCustomHex = settings.customAccentHex || getSavedCustomAccentHex();
  const wsAccentOverride = activeWorkspace?.accentOverride?.trim() ?? '';
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const wsThemeOverride = activeWorkspace?.themeOverride;
  const displayedTheme = wsThemeOverride
    ? wsThemeOverride
    : settings.themeScheduleEnabled
      ? resolveScheduledTheme(settings)
      : settings.theme;
  const darkPolarity = isPrivateMode || isDarkTheme(displayedTheme);
  const workspaceTintHex =
    !wsAccentOverride && activeWorkspace?.color
      ? getGroupColorHex(activeWorkspace.color, darkPolarity)
      : undefined;
  const effectivePreviewAccentId = wsAccentOverride
    ? wsAccentOverride.startsWith('#')
      ? 'custom'
      : wsAccentOverride
    : accentId;
  const effectivePreviewCustomHex = wsAccentOverride.startsWith('#')
    ? wsAccentOverride
    : wsAccentOverride
      ? ''
      : effectiveCustomHex;
  const ecoReduced = shouldReduceMotionForEco(
    settings.eco.mode,
    undefined,
    settings.eco.reduceMotion
  );
  const highContrast = Boolean(settings.highContrast);
  const globalAccent = resolveActiveAccent(accentId, effectiveCustomHex, darkPolarity);

  const [hexInput, setHexInput] = useState(globalAccent.hex);
  const [hexError, setHexError] = useState('');
  const [wallpaperInput, setWallpaperInput] = useState(ntpWidgets.customWallpaperUrl ?? '');
  const [wallpaperInvalidAttempt, setWallpaperInvalidAttempt] = useState(false);
  const [wallpaperUploadError, setWallpaperUploadError] = useState('');
  const [ntpBackdrop, setNtpBackdrop] = useState<string>(() => loadBackdrop());
  const [mods, setMods] = useState<AetherModManifest[]>(() => settings.aetherMods ?? []);
  const [modName, setModName] = useState('');
  const [modTokenKey, setModTokenKey] = useState('--mod-radius-scale');
  const [modTokenValue, setModTokenValue] = useState('1.15');
  const [grainIntensity, setGrainIntensity] = useState<number>(() =>
    typeof settings.studioPalette?.grainIntensity === 'number'
      ? settings.studioPalette.grainIntensity
      : settings.studioPalette?.microGrain
        ? 35
        : 0
  );
  const [studioPaletteDraft, setStudioPaletteDraft] = useState<StudioPaletteConfig | null>(null);
  const colorPickerTimerRef = useRef<number | null>(null);
  const colorPickerRafRef = useRef<number | null>(null);
  const pendingCustomAccentHexRef = useRef<string | null>(null);
  const studioPaletteTimerRef = useRef<number | null>(null);
  const studioPaletteLatestRef = useRef<StudioPaletteConfig | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    setHexInput(globalAccent.hex);
    setHexError('');
  }, [globalAccent.hex]);

  useEffect(() => {
    if (studioPaletteTimerRef.current !== null) return;
    setStudioPaletteDraft(null);
    setGrainIntensity(
      typeof settings.studioPalette?.grainIntensity === 'number'
        ? settings.studioPalette.grainIntensity
        : settings.studioPalette?.microGrain
          ? 35
          : 0
    );
  }, [settings.studioPalette]);

  useEffect(() => {
    setWallpaperInput(ntpWidgets.customWallpaperUrl ?? '');
    setWallpaperInvalidAttempt(false);
  }, [ntpWidgets.customWallpaperUrl]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (colorPickerRafRef.current !== null) window.cancelAnimationFrame(colorPickerRafRef.current);
      if (colorPickerTimerRef.current !== null) {
        window.clearTimeout(colorPickerTimerRef.current);
        colorPickerTimerRef.current = null;
        const pendingHex = pendingCustomAccentHexRef.current;
        pendingCustomAccentHexRef.current = null;
        if (pendingHex) {
          void api.settings
            .update({ accentId: 'custom', customAccentHex: pendingHex })
            .catch((err) => logIgnoredError('ThemeAppearanceSection.flushAccent', err));
        }
      }
      if (studioPaletteTimerRef.current !== null) {
        window.clearTimeout(studioPaletteTimerRef.current);
        studioPaletteTimerRef.current = null;
        const latest = studioPaletteLatestRef.current;
        studioPaletteLatestRef.current = null;
        if (latest) {
          void api.settings
            .update({ studioPalette: latest })
            .catch((err) => logIgnoredError('ThemeAppearanceSection.flushStudioPalette', err));
        }
      }
    };
  }, [api]);

  useEffect(() => {
    setMods(settings.aetherMods ?? []);
  }, [settings.aetherMods]);

  useEffect(() => {
    let active = true;
    if (typeof api.mods?.list === 'function') {
      void api.mods
        .list()
        .then((list) => {
          if (active && Array.isArray(list)) setMods(list);
        })
        .catch((err) => logIgnoredError('ThemeAppearanceSection.listMods', err));
    }
    const unsub = api.on?.modsUpdated?.((next) => {
      if (active && Array.isArray(next)) setMods(next);
    });
    return () => {
      active = false;
      unsub?.();
    };
  }, [api]);

  useEffect(() => {
    const onBackdropChanged = (e: Event) => {
      const detail = (e as CustomEvent<string>).detail;
      if (typeof detail === 'string' && detail) setNtpBackdrop(detail);
    };
    const onStorage = (e: StorageEvent) => {
      if (e.key === BACKDROP_KEY) setNtpBackdrop(loadBackdrop());
    };
    window.addEventListener('aether:ntp-backdrop-changed', onBackdropChanged);
    window.addEventListener('storage', onStorage);
    return () => {
      window.removeEventListener('aether:ntp-backdrop-changed', onBackdropChanged);
      window.removeEventListener('storage', onStorage);
    };
  }, []);

  const updateSetting = (patch: Partial<BrowserSettings>, onRollback?: () => void) => {
    void api.settings
      .update(patch)
      .then(() => {
        if (mountedRef.current) onSettingSaved?.();
      })
      .catch((err) => {
        onRollback?.();
        if (mountedRef.current) {
          showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
        } else {
          logIgnoredError('ThemeAppearanceSection.updateSetting', err);
        }
      });
  };

  const handleSelectPresetAccent = (id: string) => {
    if (colorPickerTimerRef.current !== null) {
      window.clearTimeout(colorPickerTimerRef.current);
      colorPickerTimerRef.current = null;
      pendingCustomAccentHexRef.current = null;
    }
    if (colorPickerRafRef.current !== null) {
      window.cancelAnimationFrame(colorPickerRafRef.current);
      colorPickerRafRef.current = null;
    }
    const prevAccentId = accentId;
    const prevCustomHex = effectiveCustomHex;
    setHexError('');
    saveAccentId(id);
    saveCustomAccentHex('');
    setAccentId(id);
    setCustomAccentHex('');
    if (!wsAccentOverride) {
      applySettingsTheme(settings, {
        theme: displayedTheme,
        accentId: id,
        ecoReducedMotion: ecoReduced,
        customAccentHex: '',
        highContrast,
        workspaceTintHex,
        isPrivateMode,
      });
    }
    updateSetting({ accentId: id, customAccentHex: '' }, () => {
      saveAccentId(prevAccentId);
      saveCustomAccentHex(prevCustomHex);
      if (mountedRef.current) {
        setAccentId(prevAccentId);
        setCustomAccentHex(prevCustomHex);
      }
      if (!wsAccentOverride) {
        applySettingsTheme(settings, {
          theme: displayedTheme,
          accentId: prevAccentId,
          ecoReducedMotion: ecoReduced,
          customAccentHex: prevCustomHex,
          highContrast,
          workspaceTintHex,
          isPrivateMode,
        });
      }
    });
  };

  const handleApplyCustomHex = (raw: string, immediate = true) => {
    const normalized = normalizeHexColor(raw);
    if (!normalized) {
      setHexError(t('workspace.invalidHex'));
      return;
    }
    const prevAccentId = accentId;
    const prevCustomHex = effectiveCustomHex;
    setHexError('');
    saveAccentId('custom');
    saveCustomAccentHex(normalized);
    setAccentId('custom');
    setCustomAccentHex(normalized);
    setHexInput(normalized);
    if (!wsAccentOverride) {
      if (colorPickerRafRef.current !== null) {
        window.cancelAnimationFrame(colorPickerRafRef.current);
        colorPickerRafRef.current = null;
      }
      if (immediate) {
        applySettingsTheme(settings, {
          theme: displayedTheme,
          accentId: 'custom',
          ecoReducedMotion: ecoReduced,
          customAccentHex: normalized,
          highContrast,
          workspaceTintHex,
          isPrivateMode,
        });
      } else {
        colorPickerRafRef.current = window.requestAnimationFrame(() => {
          colorPickerRafRef.current = null;
          applySettingsTheme(settings, {
            theme: displayedTheme,
            accentId: 'custom',
            ecoReducedMotion: ecoReduced,
            customAccentHex: normalized,
            highContrast,
            workspaceTintHex,
            isPrivateMode,
          });
        });
      }
    }
    if (colorPickerTimerRef.current !== null) {
      window.clearTimeout(colorPickerTimerRef.current);
      colorPickerTimerRef.current = null;
    }
    const rollback = () => {
      saveAccentId(prevAccentId);
      saveCustomAccentHex(prevCustomHex);
      if (mountedRef.current) {
        setAccentId(prevAccentId);
        setCustomAccentHex(prevCustomHex);
        setHexInput(resolveActiveAccent(prevAccentId, prevCustomHex, darkPolarity).hex);
      }
      if (!wsAccentOverride) {
        applySettingsTheme(settings, {
          theme: displayedTheme,
          accentId: prevAccentId,
          ecoReducedMotion: ecoReduced,
          customAccentHex: prevCustomHex,
          highContrast,
          workspaceTintHex,
          isPrivateMode,
        });
      }
    };
    if (immediate) {
      pendingCustomAccentHexRef.current = null;
      updateSetting({ accentId: 'custom', customAccentHex: normalized }, rollback);
    } else {
      pendingCustomAccentHexRef.current = normalized;
      colorPickerTimerRef.current = window.setTimeout(() => {
        colorPickerTimerRef.current = null;
        pendingCustomAccentHexRef.current = null;
        updateSetting({ accentId: 'custom', customAccentHex: normalized }, rollback);
      }, 150);
    }
  };

  const handleSelectBackdrop = (id: string) => {
    setNtpBackdrop(id);
    try {
      localStorage.setItem(BACKDROP_KEY, id);
    } catch {
      // ignore storage errors
    }
    if (typeof window !== 'undefined') {
      window.dispatchEvent(new CustomEvent('aether:ntp-backdrop-changed', { detail: id }));
    }
    if (ntpWidgets.customWallpaperUrl || settings.newTabPage === 'custom') {
      setWallpaperInput('');
      setWallpaperInvalidAttempt(false);
      updateSetting({
        newTabPage: settings.newTabPage === 'custom' ? 'aether' : settings.newTabPage,
        ntpWidgets: { ...ntpWidgets, customWallpaperUrl: '' },
      });
    } else {
      onSettingSaved?.();
    }
  };

  const studioPalette: StudioPaletteConfig = {
    ...DEFAULT_STUDIO_PALETTE,
    ...(settings.studioPalette ?? {}),
    ...(studioPaletteDraft ?? {}),
  };
  const studioDarkPolarity = resolveThemePolarity(displayedTheme) === 'dark';
  const studioSurfaceHex = getEffectiveSurfaceHex(displayedTheme, highContrast);
  const studioElevatedHex = getEffectiveElevatedHex(displayedTheme, highContrast);
  const studioSurfaceHighestHex = getEffectiveTonalSurfaceHighestHex(displayedTheme, highContrast);
  const studioTokens = computeStudioPaletteTokens(
    studioPalette,
    studioDarkPolarity,
    studioSurfaceHex,
    studioElevatedHex,
    studioSurfaceHighestHex
  );

  const updateStudioPalette = (patch: Partial<StudioPaletteConfig>, immediate = false) => {
    const next: StudioPaletteConfig = { ...studioPalette, ...patch };
    setStudioPaletteDraft(next);
    studioPaletteLatestRef.current = next;
    if (!wsAccentOverride) {
      applySettingsTheme(settings, {
        theme: displayedTheme,
        accentId: effectivePreviewAccentId,
        ecoReducedMotion: ecoReduced,
        customAccentHex: effectivePreviewCustomHex,
        highContrast,
        workspaceTintHex,
        isPrivateMode,
        studioPalette: next,
      });
    }
    if (studioPaletteTimerRef.current !== null) {
      window.clearTimeout(studioPaletteTimerRef.current);
      studioPaletteTimerRef.current = null;
    }
    if (immediate) {
      updateSetting({ studioPalette: next });
      return;
    }
    studioPaletteTimerRef.current = window.setTimeout(() => {
      studioPaletteTimerRef.current = null;
      const latest = studioPaletteLatestRef.current ?? next;
      updateSetting({ studioPalette: latest });
    }, 150);
  };

  const handleSaveMod = async (mod: AetherModManifest) => {
    try {
      if (typeof api.mods?.save === 'function') {
        const next = await api.mods.save(mod);
        setMods(next);
        applyAetherModsToDocument(next, Boolean(settings.safeMode));
      } else {
        const exists = mods.some((m) => m.id === mod.id);
        const next = exists ? mods.map((m) => (m.id === mod.id ? mod : m)) : [...mods, mod];
        setMods(next);
        updateSetting({ aetherMods: next });
      }
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleCreateMod = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmedName = modName.trim();
    const cleanKey = modTokenKey.trim();
    const cleanVal = modTokenValue.trim();
    if (!trimmedName || !/^--mod-[a-z0-9-]+$/i.test(cleanKey) || !cleanVal) {
      showToast(t('common.actionFailed'), 'error');
      return;
    }
    const newMod: AetherModManifest = {
      id: `mod-${Date.now()}`,
      name: trimmedName,
      version: '1.0.0',
      enabled: true,
      tokens: { [cleanKey]: cleanVal },
    };
    try {
      if (typeof api.mods?.save === 'function') {
        const next = await api.mods.save(newMod);
        setMods(next);
        applyAetherModsToDocument(next, Boolean(settings.safeMode));
      } else {
        const next = [...mods, newMod];
        setMods(next);
        updateSetting({ aetherMods: next });
      }
      setModName('');
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleToggleMod = async (id: string, enabled: boolean) => {
    if (typeof api.mods?.toggle !== 'function') return;
    try {
      const next = await api.mods.toggle(id, enabled);
      setMods(next);
      applyAetherModsToDocument(next, Boolean(settings.safeMode));
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleRemoveMod = async (id: string) => {
    if (typeof api.mods?.remove !== 'function') return;
    try {
      const next = await api.mods.remove(id);
      setMods(next);
      applyAetherModsToDocument(next, Boolean(settings.safeMode));
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const hasWsAppearanceOverride = Boolean(wsThemeOverride || wsAccentOverride);
  const activeWsDisplayName = activeWorkspace
    ? getLocalizedWorkspaceName(activeWorkspace, t)
    : '';

  return {
    settings,
    activeWorkspace,
    showToast,
    t,
    lang,
    setLang,
    languages,
    mountedRef,
    displayedTheme,
    darkPolarity,
    effectivePreviewAccentId,
    effectivePreviewCustomHex,
    ecoReduced,
    highContrast,
    workspaceTintHex,
    isPrivateMode,
    wsThemeOverride,
    hasWsAppearanceOverride,
    activeWsDisplayName,
    globalAccent,
    hexInput,
    setHexInput,
    hexError,
    setHexError,
    wallpaperInput,
    setWallpaperInput,
    wallpaperInvalidAttempt,
    setWallpaperInvalidAttempt,
    wallpaperUploadError,
    setWallpaperUploadError,
    ntpBackdrop,
    mods,
    modName,
    setModName,
    modTokenKey,
    setModTokenKey,
    modTokenValue,
    setModTokenValue,
    grainIntensity,
    setGrainIntensity,
    studioPalette,
    studioTokens,
    updateSetting,
    handleSelectPresetAccent,
    handleApplyCustomHex,
    handleSelectBackdrop,
    updateStudioPalette,
    handleSaveMod,
    handleCreateMod,
    handleToggleMod,
    handleRemoveMod,
  };
}
