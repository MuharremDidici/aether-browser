import React, { useEffect, useRef, useState } from 'react';
import {
  Check,
  Clock,
  Contrast,
  Globe,
  Image as ImageIcon,
  Palette,
  RotateCcw,
  Trash2,
  Upload,
} from 'lucide-react';
import type {
  BrowserSettings,
  ChromeStyleMode,
  NtpWidgetConfig,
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
  applyMicaBackdrop,
  applyThemeToDocument,
  getContrastTextColor,
  getSavedCustomAccentHex,
  isDarkTheme,
  normalizeHexColor,
  resolveActiveAccent,
  resolveScheduledTheme,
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
