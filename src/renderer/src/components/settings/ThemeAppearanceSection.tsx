import React, { useEffect, useRef, useState } from 'react';
import {
  AlertTriangle,
  Check,
  Clock,
  Contrast,
  Globe,
  Image as ImageIcon,
  Palette,
  Plus,
  RotateCcw,
  Sliders,
  Trash2,
  Upload,
} from 'lucide-react';
import { DEFAULT_STUDIO_PALETTE } from '@shared/constants';
import type {
  AetherModManifest,
  BrowserSettings,
  ChromeStyleMode,
  NtpWidgetConfig,
  StudioPaletteConfig,
  ThemeMode,
} from '@shared/types';
import { translateCached, useI18n } from '../../i18n';
import {
  BACKDROP_KEY,
  BACKDROPS,
  MAX_UPLOAD_WALLPAPER_BYTES,
  getBackdropLabel,
  loadBackdrop,
  toCssBackgroundImageUrl,
  validateCustomWallpaperUrl,
} from '../pages/newtab/ntpTypes';
import {
  ACCENT_PRESETS,
  THEME_DEFINITIONS,
  applyAetherModsToDocument,
  applyMicaBackdrop,
  applyThemeToDocument,
  computeStudioPaletteTokens,
  getContrastTextColor,
  getEffectiveSurfaceHex,
  getSavedCustomAccentHex,
  isDarkTheme,
  normalizeHexColor,
  resolveActiveAccent,
  resolveScheduledTheme,
  resolveThemePolarity,
  shouldReduceMotionForEco,
  saveAccentId,
  saveCustomAccentHex,
} from '../../utils/theme';
import { useApi, useSettingsCore, useTabsCore, useToast } from '../../store/useBrowserStore';
import { getLocalizedWorkspaceName } from '../TabItem';
import { ToggleSwitch } from '../ToggleSwitch';
import { SectionTitle, SettingCard, SettingRow } from './SettingsPrimitives';

export const ThemeAppearanceSection: React.FC<{
  compact?: boolean;
  ntpWidgets: NtpWidgetConfig;
  onUpdateNtpWidgets: (patch: Partial<NtpWidgetConfig>) => Promise<void>;
  onSettingSaved?: () => void;
}> = ({ compact = false, ntpWidgets, onUpdateNtpWidgets, onSettingSaved }) => {
  const api = useApi();
  const { settings, accentId, setAccentId, setCustomAccentHex } = useSettingsCore();
  const { activeWorkspace } = useTabsCore();
  const { showToast } = useToast();
  const { t, lang, setLang, languages } = useI18n();

  const effectiveCustomHex = settings.customAccentHex || getSavedCustomAccentHex();
  const wsAccentOverride = activeWorkspace?.accentOverride?.trim() ?? '';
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
  const ecoReduced = shouldReduceMotionForEco(settings.eco.mode);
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
  const [modTokenKey, setModTokenKey] = useState('--mod-radius');
  const [modTokenValue, setModTokenValue] = useState('14px');
  const [grainIntensity, setGrainIntensity] = useState<number>(() =>
    settings.studioPalette?.microGrain ? 35 : 0
  );
  const colorPickerTimerRef = useRef<number | null>(null);
  const colorPickerRafRef = useRef<number | null>(null);
  const wallpaperFileRef = useRef<HTMLInputElement>(null);
  const activeFileReaderRef = useRef<FileReader | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    setHexInput(globalAccent.hex);
    setHexError('');
  }, [globalAccent.hex]);

  useEffect(() => {
    setWallpaperInput(ntpWidgets.customWallpaperUrl ?? '');
    setWallpaperInvalidAttempt(false);
  }, [ntpWidgets.customWallpaperUrl]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (activeFileReaderRef.current) {
        activeFileReaderRef.current.abort();
        activeFileReaderRef.current = null;
      }
      if (colorPickerTimerRef.current !== null) {
        window.clearTimeout(colorPickerTimerRef.current);
      }
      if (colorPickerRafRef.current !== null) {
        window.cancelAnimationFrame(colorPickerRafRef.current);
      }
    };
  }, []);

  useEffect(() => {
    setMods(settings.aetherMods ?? []);
  }, [settings.aetherMods]);

  useEffect(() => {
    let active = true;
    if (typeof api.mods?.list === 'function') {
      void api.mods
        .list()
        .then((list) => {
          if (active && Array.isArray(list)) {
            setMods(list);
          }
        })
        .catch(() => {});
    }
    const unsub = api.on?.modsUpdated?.((next) => {
      if (active && Array.isArray(next)) {
        setMods(next);
      }
    });
    return () => {
      active = false;
      unsub?.();
    };
  }, [api]);

  useEffect(() => {
    const onBackdropChanged = (e: Event) => {
      const detail = (e as CustomEvent<string>).detail;
      if (typeof detail === 'string' && detail) {
        setNtpBackdrop(detail);
      }
    };
    const onStorage = (e: StorageEvent) => {
      if (e.key === BACKDROP_KEY) {
        setNtpBackdrop(loadBackdrop());
      }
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
        onSettingSaved?.();
      })
      .catch((err) => {
        onRollback?.();
        showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
      });
  };

  const handleSelectPresetAccent = (id: string) => {
    if (colorPickerTimerRef.current !== null) {
      window.clearTimeout(colorPickerTimerRef.current);
      colorPickerTimerRef.current = null;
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
      applyThemeToDocument(displayedTheme, id, ecoReduced, '', highContrast);
    }
    updateSetting({ accentId: id, customAccentHex: '' }, () => {
      saveAccentId(prevAccentId);
      saveCustomAccentHex(prevCustomHex);
      setAccentId(prevAccentId);
      setCustomAccentHex(prevCustomHex);
      if (!wsAccentOverride) {
        applyThemeToDocument(
          displayedTheme,
          prevAccentId,
          ecoReduced,
          prevCustomHex,
          highContrast
        );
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
      if (immediate) {
        if (colorPickerRafRef.current !== null) {
          window.cancelAnimationFrame(colorPickerRafRef.current);
          colorPickerRafRef.current = null;
        }
        applyThemeToDocument(displayedTheme, 'custom', ecoReduced, normalized, highContrast);
      } else {
        if (colorPickerRafRef.current !== null) {
          window.cancelAnimationFrame(colorPickerRafRef.current);
        }
        colorPickerRafRef.current = window.requestAnimationFrame(() => {
          colorPickerRafRef.current = null;
          applyThemeToDocument(displayedTheme, 'custom', ecoReduced, normalized, highContrast);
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
      setAccentId(prevAccentId);
      setCustomAccentHex(prevCustomHex);
      setHexInput(resolveActiveAccent(prevAccentId, prevCustomHex, darkPolarity).hex);
      if (!wsAccentOverride) {
        applyThemeToDocument(
          displayedTheme,
          prevAccentId,
          ecoReduced,
          prevCustomHex,
          highContrast
        );
      }
    };
    if (immediate) {
      updateSetting({ accentId: 'custom', customAccentHex: normalized }, rollback);
    } else {
      colorPickerTimerRef.current = window.setTimeout(() => {
        colorPickerTimerRef.current = null;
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
  };
  const studioDarkPolarity = resolveThemePolarity(displayedTheme) === 'dark';
  const studioSurfaceHex = getEffectiveSurfaceHex(displayedTheme, highContrast);
  const studioTokens = computeStudioPaletteTokens(
    studioPalette,
    studioDarkPolarity,
    studioSurfaceHex
  );

  const updateStudioPalette = (patch: Partial<StudioPaletteConfig>) => {
    const next: StudioPaletteConfig = { ...studioPalette, ...patch };
    if (!wsAccentOverride) {
      applyThemeToDocument(
        displayedTheme,
        effectivePreviewAccentId,
        ecoReduced,
        effectivePreviewCustomHex,
        highContrast,
        undefined,
        undefined,
        undefined,
        next
      );
    }
    updateSetting({ studioPalette: next });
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
    try {
      if (typeof api.mods?.toggle === 'function') {
        const next = await api.mods.toggle(id, enabled);
        setMods(next);
        applyAetherModsToDocument(next, Boolean(settings.safeMode));
      }
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleRemoveMod = async (id: string) => {
    try {
      if (typeof api.mods?.remove === 'function') {
        const next = await api.mods.remove(id);
        setMods(next);
        applyAetherModsToDocument(next, Boolean(settings.safeMode));
      }
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  return (
    <>
      <SectionTitle title={t('settings.appearance')} desc={t('settings.appearanceDesc')} />

      {hasWsAppearanceOverride && activeWorkspace && (
        <div className="rounded-[14px] bg-[var(--aether-tonal-teal-soft)] px-4 py-3 text-[12px] text-[var(--aether-tonal-on-teal-soft)] leading-snug">
          {t('settings.workspaceThemeOverrideNotice', { workspace: activeWsDisplayName })}
        </div>
      )}

      {/* Browser Language */}
      <SettingCard title={t('settings.languageTitle')}>
        <div className={`grid gap-2.5 ${compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-5'}`}>
          {languages.map((l) => (
            <button
              key={l.code}
              type="button"
              aria-pressed={lang === l.code}
              onClick={() => {
                void setLang(l.code).then(() => {
                  onSettingSaved?.();
                  showToast(`${translateCached(l.code, 'common.language')}: ${l.nativeName}`, 'success');
                });
              }}
              className={`flex items-center justify-center gap-1.5 py-2.5 px-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium transition-colors ${
                lang === l.code
                  ? 'ring-2 ring-[var(--aether-tonal-indigo)] text-chrome font-semibold'
                  : 'text-chrome-secondary hover:bg-[var(--aether-tonal-surface)] hover:text-chrome'
              }`}
            >
              <Globe className={`w-3.5 h-3.5 shrink-0 ${lang === l.code ? 'text-[var(--aether-tonal-indigo)]' : ''}`} />
              <span className="truncate">{l.nativeName}</span>
            </button>
          ))}
        </div>
      </SettingCard>

      {/* 8 Curated Theme Cards (4x2 grid) */}
      <SettingCard
        title={t('settings.theme')}
        headerAction={
          <div className="flex items-center gap-1.5 flex-wrap">
            {wsThemeOverride && activeWorkspace && (
              <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-medium">
                {activeWsDisplayName} · {t('workspace.customThemeBadge')}
              </span>
            )}
            {!wsThemeOverride && settings.themeScheduleEnabled && (
              <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-medium">
                <Clock className="w-3 h-3" />
                {t('settings.themeSchedule')}
              </span>
            )}
          </div>
        }
      >
        <div className={`grid gap-2.5 ${compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-4'}`}>
          {THEME_DEFINITIONS.map((th) => {
            const active = settings.theme === th.id;
            const isSystem = th.id === 'system';
            return (
              <button
                key={th.id}
                type="button"
                aria-pressed={active}
                onClick={() => updateSetting({ theme: th.id as ThemeMode })}
                className={`group flex flex-col gap-2 p-2.5 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-left transition-colors ${
                  active
                    ? 'ring-2 ring-[var(--aether-tonal-indigo)]'
                    : 'hover:bg-[var(--aether-tonal-surface)]'
                }`}
              >
                <div
                  className="w-full h-11 rounded-[8px] overflow-hidden flex border"
                  style={{
                    background: isSystem
                      ? 'linear-gradient(135deg, #111416 50%, #f2f3f7 50%)'
                      : th.swatches.bg,
                    borderColor: th.swatches.border,
                  }}
                >
                  {!isSystem && (
                    <div className="flex-1 p-1.5 flex items-end gap-1.5">
                      <span
                        className="h-5 flex-1 rounded-[4px] border"
                        style={{
                          backgroundColor: th.swatches.surface,
                          borderColor: th.swatches.border,
                        }}
                      />
                      <span
                        className="h-5 w-5 rounded-[4px]"
                        style={{ backgroundColor: th.swatches.elevated }}
                      />
                    </div>
                  )}
                </div>
                <div className="flex items-center justify-between gap-1 px-0.5">
                  <div className="min-w-0 flex-1">
                    <div
                      className={`text-[12px] font-medium leading-tight truncate ${
                        active ? 'text-[var(--aether-tonal-indigo)] font-semibold' : 'text-chrome'
                      }`}
                    >
                      {t(th.labelKey)}
                    </div>
                    <div className="text-[11px] text-chrome-muted leading-tight mt-0.5 truncate">
                      {getPolarityLabel(th.polarity)}
                    </div>
                  </div>
                  {active && <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)] shrink-0" />}
                </div>
              </button>
            );
          })}
        </div>
      </SettingCard>

      {/* High-Contrast AAA Mode & Automatic Day/Night Schedule */}
      <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] divide-y divide-[var(--aether-border)]">
        <div className="p-5 flex items-start justify-between gap-4">
          <div className="flex items-start gap-2.5 min-w-0">
            <Contrast className="w-4 h-4 text-[var(--aether-tonal-teal)] mt-0.5 shrink-0" />
            <div className="min-w-0">
              <div className="text-[13px] font-semibold">{t('settings.highContrast')}</div>
              <p className="text-[11.5px] text-chrome-muted mt-0.5">
                {t('settings.highContrastDesc')}
              </p>
            </div>
          </div>
          <ToggleSwitch
            ariaLabel={t('settings.highContrast')}
            checked={highContrast}
            onChange={(v) => {
              const prevHighContrast = highContrast;
              applyThemeToDocument(
                displayedTheme,
                effectivePreviewAccentId,
                ecoReduced,
                effectivePreviewCustomHex,
                v
              );
              updateSetting({ highContrast: v }, () => {
                applyThemeToDocument(
                  displayedTheme,
                  effectivePreviewAccentId,
                  ecoReduced,
                  effectivePreviewCustomHex,
                  prevHighContrast
                );
              });
            }}
          />
        </div>

        <div className="p-5 space-y-3">
          <div className="flex items-start justify-between gap-4">
            <div className="flex items-start gap-2.5 min-w-0">
              <Clock className="w-4 h-4 text-[var(--aether-tonal-teal)] mt-0.5 shrink-0" />
              <div className="min-w-0">
                <div className="text-[13px] font-semibold">{t('settings.themeSchedule')}</div>
                <p className="text-[11px] text-chrome-muted mt-0.5">
                  {t('settings.themeScheduleDesc')}
                </p>
              </div>
            </div>
            <ToggleSwitch
              ariaLabel={t('settings.themeSchedule')}
              checked={Boolean(settings.themeScheduleEnabled)}
              onChange={(v) => updateSetting({ themeScheduleEnabled: v })}
            />
          </div>

          {settings.themeScheduleEnabled && (
            <div
              className={`grid gap-3 pt-1 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}
            >
              <label className="block space-y-1">
                <span className="text-[11px] text-chrome-muted">
                  {t('settings.themeScheduleLightStart')}
                </span>
                <input
                  type="time"
                  aria-label={t('settings.themeScheduleLightStart')}
                  value={settings.themeScheduleLightStart || '07:00'}
                  onChange={(e) => updateSetting({ themeScheduleLightStart: e.target.value })}
                  className="w-full px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono outline-none"
                />
              </label>

              <label className="block space-y-1">
                <span className="text-[11px] text-chrome-muted">
                  {t('settings.themeScheduleDarkStart')}
                </span>
                <input
                  type="time"
                  aria-label={t('settings.themeScheduleDarkStart')}
                  value={settings.themeScheduleDarkStart || '20:00'}
                  onChange={(e) => updateSetting({ themeScheduleDarkStart: e.target.value })}
                  className="w-full px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono outline-none"
                />
              </label>

              <label className="block space-y-1">
                <span className="text-[11px] text-chrome-muted">
                  {t('settings.themeScheduleDayTheme')}
                </span>
                <select
                  aria-label={t('settings.themeScheduleDayTheme')}
                  value={settings.themeScheduleLightTheme || 'light'}
                  onChange={(e) =>
                    updateSetting({ themeScheduleLightTheme: e.target.value as ThemeMode })
                  }
                  className="w-full px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px]"
                >
                  <option value="light">{t('settings.themeLight')}</option>
                  <option value="paper">{t('settings.themePaper')}</option>
                </select>
              </label>

              <label className="block space-y-1">
                <span className="text-[11px] text-chrome-muted">
                  {t('settings.themeScheduleNightTheme')}
                </span>
                <select
                  aria-label={t('settings.themeScheduleNightTheme')}
                  value={settings.themeScheduleDarkTheme || 'dark'}
                  onChange={(e) =>
                    updateSetting({ themeScheduleDarkTheme: e.target.value as ThemeMode })
                  }
                  className="w-full px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px]"
                >
                  <option value="dark">{t('settings.themeDark')}</option>
                  <option value="midnight">{t('settings.themeMidnight')}</option>
                  <option value="nord">{t('settings.themeNord')}</option>
                  <option value="rose-pine">{t('settings.themeRosePine')}</option>
                  <option value="forest">{t('settings.themeForest')}</option>
                </select>
              </label>
            </div>
          )}
        </div>
      </div>

      {/* Accent Color Presets + Custom Hex Picker */}
      <SettingCard
        title={t('settings.accentColor')}
        headerAction={
          <span className="text-[11px] font-mono text-[var(--aether-tonal-teal)]">
            {globalAccent.hex}
          </span>
        }
      >
        <div className="flex items-center gap-3 flex-wrap">
          {ACCENT_PRESETS.map((p) => {
            const active = !globalAccent.isCustom && globalAccent.id === p.id;
            const checkFg = getContrastTextColor(p.hex);
            const accentLabelKey = `settings.accent${p.id.charAt(0).toUpperCase()}${p.id.slice(1)}`;
            const translatedLabel = t(accentLabelKey);
            const accentLabel = translatedLabel !== accentLabelKey ? translatedLabel : p.label;
            return (
              <button
                key={p.id}
                type="button"
                data-skip-hex-blur="true"
                aria-label={accentLabel}
                aria-pressed={active}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => handleSelectPresetAccent(p.id)}
                title={accentLabel}
                className="group flex flex-col items-center gap-1.5"
              >
                <span
                  className={`flex items-center justify-center w-8 h-8 rounded-full transition-transform ${
                    active
                      ? 'ring-2 ring-offset-2 ring-offset-[var(--aether-surface)] ring-[var(--aether-text)] scale-105'
                      : 'hover:scale-105 opacity-90 hover:opacity-100'
                  }`}
                  style={{ backgroundColor: p.hex, color: checkFg }}
                >
                  {active && <Check className="w-4 h-4 stroke-[3]" />}
                </span>
                <span
                  className={`text-[11px] ${
                    active ? 'text-chrome font-semibold' : 'text-chrome-muted'
                  }`}
                >
                  {accentLabel}
                </span>
              </button>
            );
          })}
        </div>

        {/* Custom Color Picker + Hex Input */}
        <div className="pt-3 border-t border-[var(--aether-border)] flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <Palette className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />
            <span className="text-[12px] font-medium">{t('settings.customAccent')}</span>
          </div>
          <div className="flex items-center gap-2 flex-wrap">
            <label className="relative flex items-center justify-center w-8 h-8 rounded-[10px] shadow-[var(--aether-shadow-rest)] overflow-hidden cursor-pointer shrink-0">
              <input
                type="color"
                aria-label={t('settings.customAccent')}
                value={globalAccent.hex}
                onChange={(e) => handleApplyCustomHex(e.target.value, false)}
                className="absolute inset-0 w-12 h-12 -translate-x-2 -translate-y-2 cursor-pointer border-0 p-0"
              />
            </label>
            <input
              type="text"
              aria-label={t('settings.customAccentPlaceholder')}
              value={hexInput}
              onChange={(e) => {
                setHexInput(e.target.value);
                if (hexError) setHexError('');
              }}
              onBlur={(e) => {
                if (
                  e.relatedTarget instanceof HTMLElement &&
                  e.relatedTarget.closest('[data-skip-hex-blur="true"]')
                ) {
                  return;
                }
                const normalized = normalizeHexColor(hexInput);
                if (normalized) {
                  if (!(globalAccent.isCustom && normalized === globalAccent.hex)) {
                    handleApplyCustomHex(normalized, true);
                  }
                } else {
                  setHexError(t('workspace.invalidHex'));
                  setHexInput(globalAccent.hex);
                }
              }}
              onKeyDown={(e) => {
                if (e.key === 'Enter') {
                  e.preventDefault();
                  if (normalizeHexColor(hexInput)) {
                    handleApplyCustomHex(hexInput, true);
                  } else {
                    setHexError(t('workspace.invalidHex'));
                  }
                }
              }}
              placeholder="#6366f1"
              maxLength={7}
              className="w-24 px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono outline-none"
            />
            <button
              type="button"
              data-skip-hex-blur="true"
              disabled={!normalizeHexColor(hexInput)}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => handleApplyCustomHex(hexInput, true)}
              className="px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-40"
            >
              {t('common.save')}
            </button>
            {globalAccent.isCustom && (
              <button
                type="button"
                data-skip-hex-blur="true"
                aria-label={t('settings.customAccentReset')}
                title={t('settings.customAccentReset')}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => handleSelectPresetAccent('indigo')}
                className="p-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-chrome-muted hover:text-chrome"
              >
                <RotateCcw className="w-3.5 h-3.5" />
              </button>
            )}
          </div>
        </div>
        {hexError && (
          <p className="text-[11px] text-[var(--aether-danger-fg)] text-right">{hexError}</p>
        )}
      </SettingCard>

      {/* OKLCH 2D Studio Palette */}
      <SettingCard
        title={t('studio.title')}
        headerAction={
          <div className="flex items-center gap-2">
            <span
              className="w-4 h-4 rounded-full border border-[var(--aether-border)] shrink-0"
              style={{ backgroundColor: studioTokens.accentHex }}
              title={studioTokens.accentHex}
            />
            <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono tabular-nums">
              {t('studio.contrastPass', { ratio: studioTokens.wcagRatio.toFixed(1) })}
            </span>
          </div>
        }
      >
        <div className="space-y-3">
          <div className="flex items-center justify-between gap-4">
            <div className="flex items-center gap-2 min-w-0">
              <Sliders className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />
              <span className="text-[13px] font-semibold text-chrome">
                {t('studio.customOklch')}
              </span>
            </div>
            <ToggleSwitch
              ariaLabel={t('studio.customOklch')}
              checked={Boolean(studioPalette.customOklch)}
              onChange={(v) => updateStudioPalette({ customOklch: v })}
            />
          </div>

          {/* 2D Hue × Chroma Studio Pad */}
          <div
            role="group"
            aria-label={t('studio.title')}
            onClick={(e) => {
              const rect = e.currentTarget.getBoundingClientRect();
              if (rect.width <= 0 || rect.height <= 0) return;
              const xRatio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
              const yRatio = Math.max(0, Math.min(1, 1 - (e.clientY - rect.top) / rect.height));
              updateStudioPalette({
                customOklch: true,
                hue: Math.round(xRatio * 360),
                chroma: Number((yRatio * 0.32).toFixed(2)),
              });
            }}
            className="relative h-24 w-full rounded-[14px] cursor-crosshair overflow-hidden border border-[var(--aether-border)] shadow-[var(--aether-shadow-rest)]"
            style={{
              background:
                'linear-gradient(to top, rgba(128,128,128,0.85), transparent), linear-gradient(to right, #ef4444, #f59e0b, #10b981, #06b6d4, #6366f1, #ec4899, #ef4444)',
            }}
          >
            <span
              aria-hidden="true"
              className="absolute w-3.5 h-3.5 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white shadow"
              style={{
                left: `${Math.max(0, Math.min(100, (studioPalette.hue / 360) * 100))}%`,
                top: `${Math.max(0, Math.min(100, (1 - studioPalette.chroma / 0.32) * 100))}%`,
                backgroundColor: studioTokens.accentHex,
              }}
            />
          </div>

          <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-3'}`}>
            <label className="block space-y-1">
              <div className="flex items-center justify-between text-[11px] text-chrome-secondary">
                <span>{t('studio.hue')}</span>
                <span className="font-mono tabular-nums">{Math.round(studioPalette.hue)}°</span>
              </div>
              <input
                type="range"
                min={0}
                max={360}
                step={1}
                aria-label={t('studio.hue')}
                value={studioPalette.hue}
                onChange={(e) =>
                  updateStudioPalette({ customOklch: true, hue: Number(e.target.value) })
                }
                className="w-full accent-[var(--aether-accent)] h-1.5 cursor-pointer"
              />
            </label>

            <label className="block space-y-1">
              <div className="flex items-center justify-between text-[11px] text-chrome-secondary">
                <span>{t('studio.chroma')}</span>
                <span className="font-mono tabular-nums">{studioPalette.chroma.toFixed(2)}</span>
              </div>
              <input
                type="range"
                min={0}
                max={0.32}
                step={0.01}
                aria-label={t('studio.chroma')}
                value={studioPalette.chroma}
                onChange={(e) =>
                  updateStudioPalette({ customOklch: true, chroma: Number(e.target.value) })
                }
                className="w-full accent-[var(--aether-accent)] h-1.5 cursor-pointer"
              />
            </label>

            <label className="block space-y-1">
              <div className="flex items-center justify-between text-[11px] text-chrome-secondary">
                <span>{t('studio.luminance')}</span>
                <span className="font-mono tabular-nums">{studioPalette.luminance.toFixed(2)}</span>
              </div>
              <input
                type="range"
                min={0.25}
                max={0.85}
                step={0.01}
                aria-label={t('studio.luminance')}
                value={studioPalette.luminance}
                onChange={(e) =>
                  updateStudioPalette({ customOklch: true, luminance: Number(e.target.value) })
                }
                className="w-full accent-[var(--aether-accent)] h-1.5 cursor-pointer"
              />
            </label>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-3 pt-2 border-t border-[var(--aether-border)]">
            <div className="flex items-center gap-1.5">
              <span className="text-[11px] text-chrome-muted mr-1">Polarity:</span>
              {(['dark', 'light', 'system'] as const).map((pol) => (
                <button
                  key={pol}
                  type="button"
                  aria-pressed={settings.theme === pol}
                  onClick={() => updateSetting({ theme: pol })}
                  className={`px-2.5 py-1 rounded-[10px] text-[11px] font-medium transition-colors ${
                    settings.theme === pol
                      ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold'
                      : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary'
                  }`}
                >
                  {getPolarityLabel(pol)}
                </button>
              ))}
            </div>

            <div className="flex items-center gap-1.5">
              <span className="text-[11px] text-chrome-muted">{t('studio.wcagLevel')}:</span>
              {(['AA', 'AAA'] as const).map((lvl) => (
                <button
                  key={lvl}
                  type="button"
                  aria-pressed={studioPalette.wcagLevel === lvl}
                  onClick={() => updateStudioPalette({ wcagLevel: lvl })}
                  className={`px-2.5 py-1 rounded-[10px] text-[11px] font-mono font-semibold transition-colors ${
                    studioPalette.wcagLevel === lvl
                      ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                      : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome-secondary'
                  }`}
                >
                  {lvl}
                </button>
              ))}
            </div>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-3 pt-2 border-t border-[var(--aether-border)]">
            <div className="flex items-center gap-2">
              <ToggleSwitch
                size="sm"
                ariaLabel={t('studio.microGrain')}
                checked={Boolean(studioPalette.microGrain)}
                onChange={(v) => {
                  setGrainIntensity(v ? Math.max(20, grainIntensity || 35) : 0);
                  updateStudioPalette({ microGrain: v });
                }}
              />
              <span className="text-[12px] font-medium text-chrome">{t('studio.microGrain')}</span>
            </div>
            <label className="flex items-center gap-2 text-[11px] text-chrome-muted">
              <span>Grain</span>
              <input
                type="range"
                min={0}
                max={100}
                step={5}
                aria-label="Grain Intensity"
                value={studioPalette.microGrain ? Math.max(5, grainIntensity || 35) : 0}
                onChange={(e) => {
                  const val = Number(e.target.value);
                  setGrainIntensity(val);
                  if (typeof document !== 'undefined') {
                    document.documentElement.style.setProperty(
                      '--aether-grain-opacity',
                      (val / 1000).toFixed(3)
                    );
                  }
                  updateStudioPalette({ microGrain: val > 0 });
                }}
                className="w-24 accent-[var(--aether-accent)] h-1.5 cursor-pointer"
              />
              <span className="font-mono tabular-nums w-8 text-right">
                {studioPalette.microGrain ? `${Math.max(5, grainIntensity || 35)}%` : '0%'}
              </span>
            </label>
          </div>
        </div>
      </SettingCard>

      {/* Declarative Aether Mods Manager */}
      <SettingCard
        title={t('mods.title')}
        description={t('mods.desc')}
        headerAction={
          <div className="flex items-center gap-2">
            <span className="text-[11px] text-chrome-muted">{t('mods.safeMode')}</span>
            <ToggleSwitch
              size="sm"
              ariaLabel={t('mods.safeMode')}
              checked={Boolean(settings.safeMode)}
              onChange={(v) => {
                applyAetherModsToDocument(mods, v);
                updateSetting({ safeMode: v });
              }}
            />
          </div>
        }
      >
        {settings.safeMode && (
          <div className="flex items-center gap-2 px-3 py-2 rounded-[12px] bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[var(--aether-warning-fg)] text-[11.5px]">
            <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
            <span>{t('mods.safeModeActive')}</span>
          </div>
        )}

        {mods.length === 0 ? (
          <p className="text-[12px] text-chrome-muted py-2">{t('mods.empty')}</p>
        ) : (
          <div className="space-y-2">
            {mods.map((mod) => (
              <div
                key={mod.id}
                className="flex items-center justify-between gap-3 px-3.5 py-2.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2 flex-wrap">
                    <Sliders className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)] shrink-0" />
                    <span className="text-[12.5px] font-semibold text-chrome truncate">
                      {mod.name}
                    </span>
                    <span className="text-[10.5px] font-mono text-chrome-muted">v{mod.version}</span>
                    {mod.safeModeDisabled && (
                      <span className="aether-badge bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-[10px]">
                        {t('mods.crashDisabled')}
                      </span>
                    )}
                  </div>
                  {mod.description && (
                    <p className="text-[11px] text-chrome-muted truncate mt-0.5">
                      {mod.description}
                    </p>
                  )}
                </div>
                <div className="flex items-center gap-2 shrink-0">
                  <ToggleSwitch
                    size="sm"
                    ariaLabel={`${t('mods.toggle')}: ${mod.name}`}
                    checked={mod.enabled}
                    onChange={(next) => void handleToggleMod(mod.id, next)}
                  />
                  <button
                    type="button"
                    aria-label={`${t('mods.remove')}: ${mod.name}`}
                    title={t('mods.remove')}
                    onClick={() => void handleRemoveMod(mod.id)}
                    className="p-1.5 rounded-[10px] hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}

        <form
          onSubmit={(e) => void handleCreateMod(e)}
          className="pt-2 border-t border-[var(--aether-border)] grid grid-cols-1 sm:grid-cols-4 gap-2"
        >
          <input
            type="text"
            aria-label={t('mods.title')}
            value={modName}
            onChange={(e) => setModName(e.target.value)}
            placeholder="Mod name"
            className="px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[11.5px] outline-none"
          />
          <input
            type="text"
            aria-label="Mod CSS Token"
            value={modTokenKey}
            onChange={(e) => setModTokenKey(e.target.value)}
            placeholder="--mod-radius"
            className="px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[11.5px] font-mono outline-none"
          />
          <input
            type="text"
            aria-label="Mod Token Value"
            value={modTokenValue}
            onChange={(e) => setModTokenValue(e.target.value)}
            placeholder="14px"
            className="px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[11.5px] font-mono outline-none"
          />
          <button
            type="submit"
            disabled={!modName.trim()}
            className="inline-flex items-center justify-center gap-1 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11.5px] font-semibold disabled:opacity-45"
          >
            <Plus className="w-3.5 h-3.5" />
            <span>{t('common.add')}</span>
          </button>
        </form>
      </SettingCard>

      {/* Shell Architecture (One-Bar Island / Spatial Rail / Floating Deck) + Framed Stage */}
      <SettingCard title={t('shell.title')} description={t('shell.desc')}>
        <p className="text-[11px] text-chrome-muted -mt-2">{t('settings.shellArchitectureHint')}</p>

        <div className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-3'}`}>
          {(
            [
              {
                id: 'island' as ChromeStyleMode,
                title: t('shell.island'),
                desc: t('shell.islandDesc'),
                tabLayout: 'horizontal' as const,
              },
              {
                id: 'spatial' as ChromeStyleMode,
                title: t('shell.spatial'),
                desc: t('shell.spatialDesc'),
                tabLayout: 'vertical' as const,
              },
              {
                id: 'classic' as ChromeStyleMode,
                title: t('shell.classic'),
                desc: t('shell.classicDesc'),
                tabLayout: 'horizontal' as const,
              },
            ] as const
          ).map((opt) => {
            const currentShell: ChromeStyleMode =
              settings.tabLayout === 'vertical'
                ? 'spatial'
                : settings.chromeStyle === 'classic'
                  ? 'classic'
                  : 'island';
            const active = currentShell === opt.id;
            return (
              <button
                key={opt.id}
                type="button"
                aria-pressed={active}
                onClick={() => updateSetting({ chromeStyle: opt.id, tabLayout: opt.tabLayout })}
                className={`flex flex-col gap-1.5 p-3.5 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-left transition-colors ${
                  active
                    ? 'ring-2 ring-[var(--aether-tonal-indigo)] text-chrome'
                    : 'hover:bg-[var(--aether-tonal-surface)]'
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className={`text-[12.5px] font-semibold ${active ? 'text-[var(--aether-tonal-indigo)]' : 'text-chrome'}`}>
                    {opt.title}
                  </span>
                  {active && <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)] shrink-0" />}
                </div>
                <p className="text-[11px] text-chrome-muted leading-snug">{opt.desc}</p>
              </button>
            );
          })}
        </div>

        <div className="pt-2 border-t border-[var(--aether-border)] flex items-center justify-between gap-4">
          <div className="min-w-0">
            <div className="text-[13px] font-semibold">{t('shell.framedCanvas')}</div>
            <p className="text-[11px] text-chrome-muted mt-0.5">{t('shell.framedCanvasDesc')}</p>
          </div>
          <ToggleSwitch
            ariaLabel={t('shell.framedCanvas')}
            checked={settings.framedCanvas ?? true}
            onChange={(v) => updateSetting({ framedCanvas: v })}
          />
        </div>

        <div className="pt-2 border-t border-[var(--aether-border)] flex items-center justify-between gap-4">
          <div className="min-w-0">
            <div className="text-[13px] font-semibold">{t('settings.micaBackdrop')}</div>
            <p className="text-[11px] text-chrome-muted mt-0.5">{t('settings.micaBackdropDesc')}</p>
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

      {/* Chrome Layout & Density */}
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
              className="px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono tabular-nums"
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

      {/* New Tab Page & Ambient Backdrop */}
      <SettingCard title={t('tabs.newTab')}>
        <div className="space-y-2.5 pb-3 border-b border-[var(--aether-border)]">
          <div className="text-[12px] font-medium text-chrome-muted">
            {t('settings.ntpBackdrop')}
          </div>
          <div className={`grid gap-2.5 ${compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-4'}`}>
            {BACKDROPS.map((opt) => {
              const label = getBackdropLabel(opt, t);
              const safeCustomWallpaperUrl = validateCustomWallpaperUrl(
                ntpWidgets.customWallpaperUrl
              );
              const active = ntpBackdrop === opt.id && !safeCustomWallpaperUrl;
              return (
                <button
                  key={opt.id}
                  type="button"
                  aria-pressed={active}
                  onClick={() => handleSelectBackdrop(opt.id)}
                  className={`flex flex-col items-center gap-1.5 p-2.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11px] transition-colors ${
                    active
                      ? 'ring-2 ring-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-indigo)] font-semibold'
                      : 'hover:bg-[var(--aether-tonal-surface)] text-chrome-muted'
                  }`}
                >
                  <span
                    className="w-5 h-5 rounded-full border border-chrome"
                    style={{ backgroundColor: opt.swatch }}
                  />
                  <span className="truncate max-w-full">{label}</span>
                </button>
              );
            })}
          </div>
        </div>

        <div className="divide-y divide-[var(--aether-border)]">
          <SettingRow label={t('newtab.quickDials')}>
            <ToggleSwitch
              ariaLabel={t('newtab.quickDials')}
              checked={ntpWidgets.showSpeedDial}
              onChange={(v) => void onUpdateNtpWidgets({ showSpeedDial: v })}
            />
          </SettingRow>
          <SettingRow label={t('newtab.showClock')}>
            <ToggleSwitch
              ariaLabel={t('newtab.showClock')}
              checked={ntpWidgets.showClock}
              onChange={(v) => void onUpdateNtpWidgets({ showClock: v })}
            />
          </SettingRow>
          <SettingRow label={t('newtab.activeEco')}>
            <ToggleSwitch
              ariaLabel={t('newtab.activeEco')}
              checked={ntpWidgets.showEcoStats}
              onChange={(v) => void onUpdateNtpWidgets({ showEcoStats: v })}
            />
          </SettingRow>
          <SettingRow label={t('newtab.adsBlocked')}>
            <ToggleSwitch
              ariaLabel={t('newtab.adsBlocked')}
              checked={ntpWidgets.showShieldStats}
              onChange={(v) => void onUpdateNtpWidgets({ showShieldStats: v })}
            />
          </SettingRow>
          <SettingRow label={t('notes.title')}>
            <ToggleSwitch
              ariaLabel={t('notes.title')}
              checked={ntpWidgets.showNotes}
              onChange={(v) => void onUpdateNtpWidgets({ showNotes: v })}
            />
          </SettingRow>
        </div>

        {/* Custom Wallpaper URL */}
        {(() => {
          const trimmed = wallpaperInput.trim();
          const validPreview = validateCustomWallpaperUrl(trimmed);
          const savedWallpaper = validateCustomWallpaperUrl(ntpWidgets.customWallpaperUrl);
          const showInvalid =
            (wallpaperInvalidAttempt || trimmed.length > 0) &&
            trimmed.length > 0 &&
            !validPreview;

          const handleApplyWallpaper = (e: React.FormEvent) => {
            e.preventDefault();
            if (!trimmed) {
              setWallpaperInvalidAttempt(false);
              updateSetting({
                newTabPage: settings.newTabPage === 'custom' ? 'aether' : settings.newTabPage,
                ntpWidgets: { ...ntpWidgets, customWallpaperUrl: '' },
              });
              return;
            }
            if (!validPreview) {
              setWallpaperInvalidAttempt(true);
              return;
            }
            setWallpaperInvalidAttempt(false);
            updateSetting({
              newTabPage: 'custom',
              ntpWidgets: { ...ntpWidgets, customWallpaperUrl: validPreview },
            });
          };

          const handleUploadWallpaperFile = (e: React.ChangeEvent<HTMLInputElement>) => {
            const file = e.target.files?.[0];
            e.target.value = '';
            if (!file) return;
            setWallpaperUploadError('');
            if (file.size > MAX_UPLOAD_WALLPAPER_BYTES) {
              setWallpaperUploadError(t('newtab.fileTooLarge'));
              return;
            }
            if (activeFileReaderRef.current) {
              activeFileReaderRef.current.abort();
            }
            const reader = new FileReader();
            activeFileReaderRef.current = reader;
            reader.onload = () => {
              if (!mountedRef.current || activeFileReaderRef.current !== reader) return;
              activeFileReaderRef.current = null;
              const result = typeof reader.result === 'string' ? reader.result : '';
              const valid = validateCustomWallpaperUrl(result);
              if (!valid) {
                setWallpaperUploadError(t('ntp.customWallpaperInvalid'));
                return;
              }
              setWallpaperInput(valid);
              setWallpaperInvalidAttempt(false);
              updateSetting({
                newTabPage: 'custom',
                ntpWidgets: { ...ntpWidgets, customWallpaperUrl: valid },
              });
            };
            reader.onerror = () => {
              if (!mountedRef.current || activeFileReaderRef.current !== reader) return;
              activeFileReaderRef.current = null;
              setWallpaperUploadError(t('common.actionFailed'));
            };
            reader.onabort = () => {
              if (activeFileReaderRef.current === reader) {
                activeFileReaderRef.current = null;
              }
            };
            reader.readAsDataURL(file);
          };

          return (
            <form onSubmit={handleApplyWallpaper} className="pt-3 border-t border-[var(--aether-border)] space-y-2.5">
              <div className="flex items-center justify-between gap-2 flex-wrap">
                <label
                  htmlFor="settings-ntp-wallpaper-input"
                  className="inline-flex items-center gap-1.5 text-[12px] font-medium text-chrome"
                >
                  <ImageIcon className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
                  {t('ntp.customWallpaper')}
                </label>
                <div className="flex items-center gap-1.5">
                  <input
                    ref={wallpaperFileRef}
                    type="file"
                    aria-label={t('newtab.uploadImage')}
                    accept="image/png,image/jpeg,image/webp,image/gif"
                    onChange={handleUploadWallpaperFile}
                    className="hidden"
                  />
                  <button
                    type="button"
                    onClick={() => wallpaperFileRef.current?.click()}
                    className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[11px] font-medium text-chrome"
                  >
                    <Upload className="w-3 h-3 text-[var(--aether-tonal-indigo)]" />
                    {t('newtab.uploadImage')}
                  </button>
                  {(savedWallpaper || trimmed.length > 0) && (
                    <button
                      type="button"
                      onClick={() => {
                        setWallpaperInput('');
                        setWallpaperInvalidAttempt(false);
                        setWallpaperUploadError('');
                        updateSetting({
                          newTabPage:
                            settings.newTabPage === 'custom' ? 'aether' : settings.newTabPage,
                          ntpWidgets: { ...ntpWidgets, customWallpaperUrl: '' },
                        });
                      }}
                      className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[11px] font-medium hover:opacity-90"
                    >
                      <Trash2 className="w-3 h-3" />
                      {t('ntp.customWallpaperClear')}
                    </button>
                  )}
                </div>
              </div>

              <div className="flex items-center gap-2">
                <input
                  id="settings-ntp-wallpaper-input"
                  type="text"
                  value={wallpaperInput}
                  onChange={(e) => {
                    setWallpaperInput(e.target.value);
                    setWallpaperInvalidAttempt(false);
                    setWallpaperUploadError('');
                  }}
                  placeholder={t('ntp.customWallpaperPlaceholder')}
                  className="flex-1 min-w-0 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] text-chrome outline-none"
                />
                <button
                  type="submit"
                  disabled={trimmed.length > 0 && !validPreview}
                  className="px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-40 shrink-0"
                >
                  {t('ntp.customWallpaperApply')}
                </button>
              </div>

              {(showInvalid || wallpaperUploadError) && (
                <p className="text-[11px] text-[var(--aether-danger-fg)]">
                  {wallpaperUploadError || t('ntp.customWallpaperInvalid')}
                </p>
              )}

              {validPreview && (
                <div
                  className="relative h-20 rounded-[14px] shadow-[var(--aether-shadow-rest)] overflow-hidden flex items-center justify-center"
                  style={{
                    backgroundImage: toCssBackgroundImageUrl(validPreview),
                    backgroundSize: 'cover',
                    backgroundPosition: 'center',
                    backgroundRepeat: 'no-repeat',
                  }}
                >
                  <div
                    aria-hidden="true"
                    className="absolute inset-0 bg-chrome-bg"
                    style={{ opacity: highContrast ? 0.85 : 0.65 }}
                  />
                  <span className="relative z-10 text-[11px] font-semibold text-chrome">
                    {t('ntp.customWallpaper')}
                  </span>
                </div>
              )}
            </form>
          );
        })()}
      </SettingCard>
    </>
  );
};
