import React, { useEffect, useRef, useState } from 'react';
import { Check, Globe } from 'lucide-react';
import { DEFAULT_STUDIO_PALETTE } from '@shared/constants';
import type {
  AetherModManifest,
  BrowserSettings,
  ChromeStyleMode,
  NtpWidgetConfig,
  StudioPaletteConfig,
} from '@shared/types';
import { translateCached, useI18n } from '../../i18n';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { BACKDROP_KEY, loadBackdrop } from '../pages/newtab/ntpTypes';
import {
  applyAetherModsToDocument,
  applyMicaBackdrop,
  applySettingsTheme,
  computeStudioPaletteTokens,
  getEffectiveSurfaceHex,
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
} from '../../utils/theme';
import {
  useActiveTabSummary,
  useApi,
  useSettingsCore,
  useToast,
  useWorkspaceSummary,
} from '../../store/useBrowserStore';
import { getLocalizedWorkspaceName } from '../TabItem';
import { ToggleSwitch } from '../ToggleSwitch';
import { SectionTitle, SettingCard, SettingRow } from './SettingsPrimitives';
import { ModsManagerCard } from './theme/ModsManagerCard';
import { StudioPaletteCard } from './theme/StudioPaletteCard';
import { ThemePresetsCard } from './theme/ThemePresetsCard';
import { WallpaperCard } from './theme/WallpaperCard';

export const ThemeAppearanceSection: React.FC<{
  compact?: boolean;
  ntpWidgets: NtpWidgetConfig;
  onUpdateNtpWidgets: (patch: Partial<NtpWidgetConfig>) => Promise<void>;
  onSettingSaved?: () => void;
}> = ({ compact = false, ntpWidgets, onUpdateNtpWidgets, onSettingSaved }) => {
  const api = useApi();
  const { settings, accentId, setAccentId, setCustomAccentHex } = useSettingsCore();
  const activeTab = useActiveTabSummary();
  const { activeWorkspace } = useWorkspaceSummary();
  const { showToast } = useToast();
  const { t, lang, setLang, languages } = useI18n();

  const effectiveCustomHex = settings.customAccentHex || getSavedCustomAccentHex();
  const wsAccentOverride = activeWorkspace?.accentOverride?.trim() ?? '';
  const workspaceTintHex =
    !wsAccentOverride && activeWorkspace?.color
      ? getGroupColorHex(activeWorkspace.color)
      : undefined;
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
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
  const wsThemeOverride = activeWorkspace?.themeOverride;
  const displayedTheme = wsThemeOverride
    ? wsThemeOverride
    : settings.themeScheduleEnabled
      ? resolveScheduledTheme(settings)
      : settings.theme;
  const darkPolarity = isDarkTheme(displayedTheme);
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

  const getPolarityLabel = (polarity: 'light' | 'dark' | 'system') => {
    if (polarity === 'light') return t('settings.themePolarityLight');
    if (polarity === 'dark') return t('settings.themePolarityDark');
    return t('settings.themePolarityAuto');
  };

  const hasWsAppearanceOverride = Boolean(wsThemeOverride || wsAccentOverride);
  const activeWsDisplayName = activeWorkspace
    ? getLocalizedWorkspaceName(activeWorkspace, t)
    : '';

  const studioPalette: StudioPaletteConfig = {
    ...DEFAULT_STUDIO_PALETTE,
    ...(settings.studioPalette ?? {}),
    ...(studioPaletteDraft ?? {}),
  };
  const studioDarkPolarity = resolveThemePolarity(displayedTheme) === 'dark';
  const studioSurfaceHex = getEffectiveSurfaceHex(displayedTheme, highContrast);
  const studioTokens = computeStudioPaletteTokens(
    studioPalette,
    studioDarkPolarity,
    studioSurfaceHex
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

  const currentShell: ChromeStyleMode =
    settings.tabLayout === 'vertical'
      ? 'spatial'
      : settings.chromeStyle === 'classic'
        ? 'classic'
        : 'island';

  return (
    <>
      <SectionTitle title={t('settings.appearance')} desc={t('settings.appearanceDesc')} />

      {hasWsAppearanceOverride && activeWorkspace && (
        <div className="rounded-ae-lg bg-[var(--aether-tonal-teal-soft)] px-4 py-3 text-caption text-[var(--aether-tonal-on-teal-soft)] leading-snug">
          {t('settings.workspaceThemeOverrideNotice', { workspace: activeWsDisplayName })}
        </div>
      )}

      <SettingCard title={t('settings.languageTitle')}>
        <div className={`grid gap-2.5 ${compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-4'}`}>
          {languages.map((l) => (
            <button
              key={l.code}
              type="button"
              aria-pressed={lang === l.code}
              onClick={() => {
                void setLang(l.code)
                  .then(() => {
                    if (mountedRef.current) {
                      onSettingSaved?.();
                      showToast(
                        `${translateCached(l.code, 'common.language')}: ${l.nativeName}`,
                        'success'
                      );
                    }
                  })
                  .catch((err) => {
                    logIgnoredError('ThemeAppearanceSection.setLang', err);
                    if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
                  });
              }}
              className={`flex items-center justify-center gap-1.5 py-2.5 px-3 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-caption font-medium transition-colors ${
                lang === l.code
                  ? 'ring-2 ring-[var(--aether-tonal-indigo)] text-chrome font-semibold'
                  : 'text-chrome-secondary hover:bg-[var(--aether-tonal-surface)] hover:text-chrome'
              }`}
            >
              <Globe
                className={`w-3.5 h-3.5 shrink-0 ${lang === l.code ? 'text-[var(--aether-tonal-indigo)]' : ''}`}
              />
              <span className="truncate">{l.nativeName}</span>
            </button>
          ))}
        </div>
      </SettingCard>

      <ThemePresetsCard
        compact={compact}
        settings={settings}
        displayedTheme={displayedTheme}
        darkPolarity={darkPolarity}
        effectivePreviewAccentId={effectivePreviewAccentId}
        effectivePreviewCustomHex={effectivePreviewCustomHex}
        ecoReduced={ecoReduced}
        highContrast={highContrast}
        workspaceTintHex={workspaceTintHex}
        isPrivateMode={isPrivateMode}
        wsThemeOverride={wsThemeOverride || undefined}
        activeWsDisplayName={activeWsDisplayName}
        globalAccent={globalAccent}
        hexInput={hexInput}
        hexError={hexError}
        getPolarityLabel={getPolarityLabel}
        onUpdateSetting={updateSetting}
        onSelectPresetAccent={handleSelectPresetAccent}
        onApplyCustomHex={handleApplyCustomHex}
        onHexInputChange={setHexInput}
        onHexErrorChange={setHexError}
        t={t}
      />

      <StudioPaletteCard
        compact={compact}
        theme={settings.theme}
        studioPalette={studioPalette}
        studioTokens={studioTokens}
        grainIntensity={grainIntensity}
        getPolarityLabel={getPolarityLabel}
        onUpdateStudioPalette={updateStudioPalette}
        onChangeTheme={(theme) => updateSetting({ theme })}
        onGrainIntensityChange={setGrainIntensity}
        t={t}
      />

      <ModsManagerCard
        mods={mods}
        safeMode={Boolean(settings.safeMode)}
        modName={modName}
        modTokenKey={modTokenKey}
        modTokenValue={modTokenValue}
        onModNameChange={setModName}
        onModTokenKeyChange={setModTokenKey}
        onModTokenValueChange={setModTokenValue}
        onToggleSafeMode={(v) => {
          const prevSafeMode = Boolean(settings.safeMode);
          updateSetting({ safeMode: v }, () => {
            applyAetherModsToDocument(mods, prevSafeMode);
          });
        }}
        onToggleMod={(id, enabled) => void handleToggleMod(id, enabled)}
        onRemoveMod={(id) => void handleRemoveMod(id)}
        onSaveMod={(mod) => void handleSaveMod(mod)}
        onCreateMod={(e) => void handleCreateMod(e)}
        t={t}
      />

      <SettingCard title={t('shell.title')} description={t('shell.desc')}>
        <p className="text-micro text-chrome-muted -mt-2">{t('settings.shellArchitectureHint')}</p>
        <div className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-3'}`}>
          {(
            [
              { id: 'island' as ChromeStyleMode, title: t('shell.island'), desc: t('shell.islandDesc'), tabLayout: 'horizontal' as const },
              { id: 'spatial' as ChromeStyleMode, title: t('shell.spatial'), desc: t('shell.spatialDesc'), tabLayout: 'vertical' as const },
              { id: 'classic' as ChromeStyleMode, title: t('shell.classic'), desc: t('shell.classicDesc'), tabLayout: 'horizontal' as const },
            ] as const
          ).map((opt) => {
            const active = currentShell === opt.id;
            return (
              <button
                key={opt.id}
                type="button"
                aria-pressed={active}
                onClick={() => updateSetting({ chromeStyle: opt.id, tabLayout: opt.tabLayout })}
                className={`flex flex-col gap-1.5 p-3.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-start transition-colors ${
                  active
                    ? 'ring-2 ring-[var(--aether-tonal-indigo)] text-chrome'
                    : 'hover:bg-[var(--aether-tonal-surface)]'
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className={`text-caption font-semibold ${active ? 'text-[var(--aether-tonal-indigo)]' : 'text-chrome'}`}>
                    {opt.title}
                  </span>
                  {active && <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)] shrink-0" />}
                </div>
                <p className="text-micro text-chrome-muted leading-snug">{opt.desc}</p>
              </button>
            );
          })}
        </div>

        <div className="pt-2 border-t border-[var(--aether-border)] flex items-center justify-between gap-4">
          <div className="min-w-0">
            <div className="text-body font-semibold">{t('shell.framedCanvas')}</div>
            <p className="text-micro text-chrome-muted mt-0.5">{t('shell.framedCanvasDesc')}</p>
          </div>
          <ToggleSwitch
            ariaLabel={t('shell.framedCanvas')}
            checked={settings.framedCanvas ?? true}
            onChange={(v) => updateSetting({ framedCanvas: v })}
          />
        </div>

        <div className="pt-2 border-t border-[var(--aether-border)] flex items-center justify-between gap-4">
          <div className="min-w-0">
            <div className="text-body font-semibold">{t('settings.micaBackdrop')}</div>
            <p className="text-micro text-chrome-muted mt-0.5">{t('settings.micaBackdropDesc')}</p>
          </div>
          <ToggleSwitch
            ariaLabel={t('settings.micaBackdrop')}
            checked={Boolean(settings.micaBackdrop)}
            onChange={(v) => {
              const prevMica = Boolean(settings.micaBackdrop);
              applyMicaBackdrop(v);
              updateSetting({ micaBackdrop: v }, () => {
                applyMicaBackdrop(prevMica);
              });
            }}
          />
        </div>
      </SettingCard>

      <SettingCard title={t('settings.layout')}>
        <div className="divide-y divide-[var(--aether-border)]">
          <SettingRow label={t('settings.showBookmarksBar')}>
            <ToggleSwitch
              ariaLabel={t('settings.showBookmarksBar')}
              checked={settings.showBookmarksBar}
              onChange={(v) => updateSetting({ showBookmarksBar: v })}
            />
          </SettingRow>
          <SettingRow label={t('settings.compactMode')}>
            <ToggleSwitch
              ariaLabel={t('settings.compactMode')}
              checked={settings.compactMode}
              onChange={(v) => updateSetting({ compactMode: v })}
            />
          </SettingRow>
          <SettingRow label={t('settings.defaultZoom')}>
            <select
              aria-label={t('settings.defaultZoom')}
              value={Number((settings.defaultZoomFactor ?? 1).toFixed(2))}
              onChange={(e) => updateSetting({ defaultZoomFactor: Number(e.target.value) })}
              className="px-2.5 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption font-mono tabular-nums"
            >
              {[0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5].map((zf) => (
                <option key={zf} value={zf}>
                  {Math.round(zf * 100)}%
                </option>
              ))}
            </select>
          </SettingRow>
        </div>
      </SettingCard>

      <WallpaperCard
        compact={compact}
        highContrast={highContrast}
        newTabPage={settings.newTabPage}
        ntpWidgets={ntpWidgets}
        ntpBackdrop={ntpBackdrop}
        wallpaperInput={wallpaperInput}
        wallpaperInvalidAttempt={wallpaperInvalidAttempt}
        wallpaperUploadError={wallpaperUploadError}
        onWallpaperInputChange={setWallpaperInput}
        onWallpaperInvalidAttemptChange={setWallpaperInvalidAttempt}
        onWallpaperUploadErrorChange={setWallpaperUploadError}
        onSelectBackdrop={handleSelectBackdrop}
        onUpdateNtpWidgets={onUpdateNtpWidgets}
        onUpdateSetting={(patch) => updateSetting(patch)}
        t={t}
      />
    </>
  );
};
