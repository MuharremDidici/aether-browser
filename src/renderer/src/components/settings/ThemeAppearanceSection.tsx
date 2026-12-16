import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Check,
  Clock,
  Contrast,
  Globe,
  Image as ImageIcon,
  Lock,
  Minus,
  Palette,
  RotateCcw,
  Sparkles,
  Square,
  Trash2,
  Upload,
  X,
} from 'lucide-react';
import type {
  BrowserSettings,
  ChromeStyleMode,
  NtpWidgetConfig,
  ShellEngine,
  ThemeMode,
} from '@shared/types';
import { useI18n } from '../../i18n';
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
  computeAccessibleAccentText,
  getContrastRatio,
  getContrastTextColor,
  getSavedCustomAccentHex,
  normalizeHexColor,
  resolveActiveAccent,
  resolveScheduledTheme,
  resolveThemePolarity,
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
  const activeAccent = resolveActiveAccent(effectivePreviewAccentId, effectivePreviewCustomHex);
  const globalAccent = resolveActiveAccent(accentId, effectiveCustomHex);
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

  const ecoReduced = settings.eco.mode === 'eco' || settings.eco.mode === 'ultra-eco';
  const highContrast = Boolean(settings.highContrast);
  const wsThemeOverride = activeWorkspace?.themeOverride;
  const displayedTheme = wsThemeOverride
    ? wsThemeOverride
    : settings.themeScheduleEnabled
      ? resolveScheduledTheme(settings)
      : settings.theme;
  const activePolarity = resolveThemePolarity(displayedTheme);
  const previewSuccessFg =
    activePolarity === 'dark'
      ? highContrast
        ? '#a7f3d0'
        : '#6ee7b7'
      : highContrast
        ? '#064e3b'
        : '#065f46';
  const activeThemeDef =
    THEME_DEFINITIONS.find((def) => def.id === displayedTheme) ?? THEME_DEFINITIONS[0]!;

  const previewSwatches = useMemo(() => {
    const base =
      displayedTheme !== 'system'
        ? activeThemeDef.swatches
        : (
            THEME_DEFINITIONS.find((d) => d.id === (activePolarity === 'dark' ? 'dark' : 'light')) ??
            activeThemeDef
          ).swatches;
    if (!highContrast) return base;
    return activePolarity === 'dark'
      ? {
          bg: '#000000',
          surface: '#050508',
          elevated: '#11131a',
          border: 'rgba(255,255,255,0.42)',
          text: '#ffffff',
        }
      : {
          bg: '#ffffff',
          surface: '#ffffff',
          elevated: '#f1f5f9',
          border: '#334155',
          text: '#000000',
        };
  }, [displayedTheme, activePolarity, activeThemeDef, highContrast]);

  const accentFg = getContrastTextColor(activeAccent.hex);
  const buttonContrast = getContrastRatio(activeAccent.hex, accentFg);
  const accentText = computeAccessibleAccentText(
    activeAccent.hex,
    activePolarity === 'dark',
    previewSwatches.surface,
    highContrast ? 7.0 : 4.5
  );
  const textContrast = getContrastRatio(accentText, previewSwatches.surface);
  const badgeContrast = highContrast ? textContrast : buttonContrast;
  const badgeLabel =
    highContrast && badgeContrast >= 7.0
      ? t('settings.contrastBadgeAaa')
      : t('settings.contrastBadge');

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
      setHexInput(resolveActiveAccent(prevAccentId, prevCustomHex).hex);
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
        <div className="rounded-xl bg-[var(--aether-info-bg)] border border-accent/40 px-3.5 py-2.5 text-[12px] text-[var(--aether-info-fg)] leading-snug">
          {t('settings.workspaceThemeOverrideNotice', { workspace: activeWsDisplayName })}
        </div>
      )}

      {/* Live Interactive Browser Chrome Preview */}
      <div className="surface-specular rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3">
        <div className="flex items-center justify-between gap-2">
          <span className="text-[11px] font-semibold uppercase tracking-wider text-chrome-muted flex items-center gap-1.5">
            <Sparkles className="w-3.5 h-3.5 text-accent" />
            {t('settings.livePreview')}
          </span>
          <span className="text-[11px] font-mono px-2 py-0.5 rounded-full bg-chrome-elevated border border-chrome text-chrome-muted tabular-nums">
            {badgeLabel}: {badgeContrast.toFixed(1)}:1
          </span>
        </div>

        <div
          className="rounded-xl overflow-hidden border"
          style={{
            backgroundColor: previewSwatches.bg,
            borderColor: previewSwatches.border,
            color: previewSwatches.text,
          }}
        >
          {/* Mini Windows Titlebar */}
          <div
            className="flex items-center justify-between gap-2 px-2.5 h-7 border-b"
            style={{
              backgroundColor: previewSwatches.bg,
              borderColor: previewSwatches.border,
            }}
          >
            <div className="flex items-center gap-1.5 min-w-0">
              <div
                className="relative flex items-center gap-1.5 px-2.5 h-5 rounded-t-md text-[10px] font-medium mt-1 border-t border-x"
                style={{
                  backgroundColor: previewSwatches.surface,
                  borderColor: previewSwatches.border,
                }}
              >
                <span
                  className="absolute top-0 left-2 right-2 h-[2px] rounded-b-full"
                  style={{ backgroundColor: activeAccent.hex }}
                />
                <span>Aether</span>
              </div>
              <div
                className="px-2 h-4 rounded text-[10px] opacity-65 flex items-center"
                style={{ backgroundColor: previewSwatches.elevated }}
              >
                Docs
              </div>
            </div>
            <div className="flex items-center gap-1.5 opacity-60 shrink-0" aria-hidden="true">
              <Minus className="w-2.5 h-2.5" />
              <Square className="w-2 h-2" />
              <X className="w-2.5 h-2.5" />
            </div>
          </div>

          {/* Mini Toolbar + Omnibox */}
          <div
            className="flex items-center gap-2 px-2.5 h-8 border-b"
            style={{
              backgroundColor: previewSwatches.surface,
              borderColor: previewSwatches.border,
            }}
          >
            <div
              className="flex-1 flex items-center gap-1.5 px-2.5 h-5 rounded-full border text-[10px]"
              style={{
                backgroundColor: previewSwatches.elevated,
                borderColor: previewSwatches.border,
              }}
            >
              <Lock className="w-2.5 h-2.5 shrink-0" style={{ color: previewSuccessFg }} />
              <span className="opacity-80 truncate">aether://newtab</span>
            </div>
            <span
              className="px-2 py-0.5 rounded-md text-[10px] font-semibold shrink-0"
              style={{ backgroundColor: activeAccent.hex, color: accentFg }}
            >
              {settings.compactMode ? t('settings.compactMode') : t('settings.standardDensity')}
            </span>
          </div>

          {/* Mini Viewport */}
          <div
            className="p-3 flex items-center gap-3"
            style={{
              backgroundImage: `radial-gradient(ellipse 75% 80% at 50% -10%, ${activeAccent.hex}26, transparent 72%)`,
            }}
          >
            {settings.tabLayout === 'vertical' && (
              <div
                className="w-12 h-12 rounded-lg border p-1 space-y-1 shrink-0"
                style={{
                  backgroundColor: previewSwatches.surface,
                  borderColor: previewSwatches.border,
                }}
              >
                <div
                  className="h-2 rounded"
                  style={{ backgroundColor: activeAccent.hex, opacity: 0.9 }}
                />
                <div
                  className="h-2 rounded opacity-45"
                  style={{ backgroundColor: previewSwatches.elevated }}
                />
                <div
                  className="h-2 rounded opacity-45"
                  style={{ backgroundColor: previewSwatches.elevated }}
                />
              </div>
            )}
            <div
              className="flex-1 rounded-xl border p-2.5 flex items-center justify-between gap-2"
              style={{
                backgroundColor: previewSwatches.surface,
                borderColor: previewSwatches.border,
              }}
            >
              <div className="space-y-1 min-w-0">
                <div
                  className="text-[11px] font-semibold truncate"
                  style={{ color: highContrast ? accentText : previewSwatches.text }}
                >
                  {t(activeThemeDef.labelKey)}
                </div>
                <div className="text-[10px] opacity-70 truncate">
                  {settings.tabLayout === 'vertical'
                    ? t('settings.tabVertical')
                    : t('settings.tabHorizontal')}
                </div>
              </div>
              <span
                className="px-2.5 py-1 rounded-lg text-[10px] font-semibold shrink-0"
                style={{ backgroundColor: activeAccent.hex, color: accentFg }}
              >
                {t('common.active')}
              </span>
            </div>
          </div>
        </div>
      </div>

      {/* Browser Language */}
      <SettingCard title={t('settings.languageTitle')}>
        <div className={`grid gap-2 ${compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-5'}`}>
          {languages.map((l) => (
            <button
              key={l.code}
              type="button"
              aria-pressed={lang === l.code}
              onClick={() => {
                setLang(l.code);
                onSettingSaved?.();
                showToast(`${t('common.language')}: ${l.nativeName}`, 'success');
              }}
              className={`flex items-center justify-center gap-1.5 py-2 px-3 rounded-xl border text-[12px] font-medium transition-colors ${
                lang === l.code
                  ? 'border-accent bg-accent-soft text-accent font-semibold'
                  : 'border-chrome bg-chrome-bg hover:bg-chrome-hover'
              }`}
            >
              <Globe className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{l.nativeName}</span>
            </button>
          ))}
        </div>
      </SettingCard>

      {/* 8 Curated Zero-GPU Theme Cards */}
      <SettingCard
        title={t('settings.theme')}
        headerAction={
          <div className="flex items-center gap-1.5 flex-wrap">
            {wsThemeOverride && activeWorkspace && (
              <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-accent-soft text-accent text-[11px] font-medium">
                {activeWsDisplayName} · {t('workspace.customThemeBadge')}
              </span>
            )}
            {!wsThemeOverride && settings.themeScheduleEnabled && (
              <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)] text-[11px] font-medium">
                <Clock className="w-3 h-3" />
                {t('settings.themeSchedule')}
              </span>
            )}
          </div>
        }
      >
        <div className={`grid gap-3 ${compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-4'}`}>
          {THEME_DEFINITIONS.map((th) => {
            const active = settings.theme === th.id;
            const isSystem = th.id === 'system';
            return (
              <button
                key={th.id}
                type="button"
                aria-pressed={active}
                onClick={() => updateSetting({ theme: th.id as ThemeMode })}
                className={`group flex flex-col gap-2 p-2 rounded-2xl border text-left transition-colors ${
                  active
                    ? 'border-accent bg-accent-soft'
                    : 'border-chrome bg-chrome-bg hover:border-[var(--aether-border-strong)]'
                }`}
              >
                <div
                  className="w-full h-14 rounded-xl overflow-hidden flex flex-col border"
                  style={{
                    background: isSystem
                      ? 'linear-gradient(135deg, #090a0f 50%, #f4f5f8 50%)'
                      : th.swatches.bg,
                    borderColor: th.swatches.border,
                  }}
                >
                  <div
                    className="h-4 px-1.5 flex items-center justify-between gap-1"
                    style={{
                      backgroundColor: isSystem ? '#161a25' : th.swatches.surface,
                    }}
                  >
                    <span
                      className="h-1.5 w-8 rounded-full"
                      style={{ backgroundColor: activeAccent.hex, opacity: 0.85 }}
                    />
                    <span className="flex items-center gap-1 opacity-55" aria-hidden="true">
                      <span
                        className="w-1.5 h-0.5 rounded-full"
                        style={{ backgroundColor: th.swatches.text }}
                      />
                      <span
                        className="w-1.5 h-1.5 border"
                        style={{ borderColor: th.swatches.text }}
                      />
                    </span>
                  </div>
                  <div className="flex-1 p-1.5 flex gap-1.5">
                    <div
                      className="w-1/3 rounded-md"
                      style={{
                        backgroundColor: isSystem ? '#1f2433' : th.swatches.elevated,
                      }}
                    />
                    <div
                      className="flex-1 rounded-md p-1 flex flex-col justify-between"
                      style={{
                        backgroundColor: isSystem ? activeAccent.hex : th.swatches.surface,
                        opacity: isSystem ? 0.85 : 1,
                      }}
                    >
                      {!isSystem && (
                        <>
                          <span
                            className="h-1 w-3/4 rounded-full opacity-75"
                            style={{ backgroundColor: th.swatches.text }}
                          />
                          <span
                            className="h-1 w-1/2 rounded-full opacity-60"
                            style={{ backgroundColor: activeAccent.hex }}
                          />
                        </>
                      )}
                    </div>
                  </div>
                </div>
                <div className="flex items-start justify-between gap-1 px-0.5 min-h-[30px]">
                  <div className="min-w-0 flex-1">
                    <div
                      className={`text-[11.5px] font-medium leading-tight truncate ${
                        active ? 'text-accent font-semibold' : 'text-chrome'
                      }`}
                    >
                      {t(th.labelKey)}
                    </div>
                    <div className="text-[10.5px] text-chrome-muted leading-tight mt-0.5 truncate">
                      {getPolarityLabel(th.polarity)}
                    </div>
                  </div>
                  {active && <Check className="w-3.5 h-3.5 text-accent shrink-0 mt-0.5" />}
                </div>
              </button>
            );
          })}
        </div>
      </SettingCard>

      {/* High-Contrast AAA Mode & Automatic Day/Night Schedule */}
      <div className="surface-specular rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-4">
        <div className="flex items-start justify-between gap-4">
          <div className="flex items-start gap-2.5 min-w-0">
            <Contrast className="w-4 h-4 text-accent mt-0.5 shrink-0" />
            <div className="min-w-0">
              <div className="text-[13px] font-semibold">{t('settings.highContrast')}</div>
              <p className="text-[11px] text-chrome-muted mt-0.5">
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

        <div className="pt-3 border-t border-chrome space-y-3">
          <div className="flex items-start justify-between gap-4">
            <div className="flex items-start gap-2.5 min-w-0">
              <Clock className="w-4 h-4 text-accent mt-0.5 shrink-0" />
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
                  className="w-full px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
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
                  className="w-full px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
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
                  className="w-full px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px]"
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
                  className="w-full px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px]"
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
        headerAction={<span className="text-[11px] font-mono text-chrome-muted">{globalAccent.hex}</span>}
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
        <div className="pt-3 border-t border-chrome flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <Palette className="w-4 h-4 text-accent shrink-0" />
            <span className="text-[12px] font-medium">{t('settings.customAccent')}</span>
          </div>
          <div className="flex items-center gap-2 flex-wrap">
            <label className="relative flex items-center justify-center w-8 h-8 rounded-lg border border-chrome overflow-hidden cursor-pointer shrink-0">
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
              className="w-24 px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
            />
            <button
              type="button"
              data-skip-hex-blur="true"
              disabled={!normalizeHexColor(hexInput)}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => handleApplyCustomHex(hexInput, true)}
              className="px-3 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90 disabled:opacity-40"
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
                className="p-1.5 rounded-lg bg-chrome-bg border border-chrome text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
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
                className={`flex flex-col gap-1.5 p-3 rounded-xl border text-left transition-colors ${
                  active
                    ? 'border-accent bg-accent-soft text-chrome'
                    : 'border-chrome bg-chrome-bg hover:border-chrome-strong hover:bg-chrome-hover'
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className={`text-[12.5px] font-semibold ${active ? 'text-accent' : 'text-chrome'}`}>
                    {opt.title}
                  </span>
                  {active && <Check className="w-3.5 h-3.5 text-accent shrink-0" />}
                </div>
                <p className="text-[11px] text-chrome-muted leading-snug">{opt.desc}</p>
              </button>
            );
          })}
        </div>

        <div className="pt-2 border-t border-chrome flex items-center justify-between gap-4">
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

        <div className="pt-2 border-t border-chrome flex items-center justify-between gap-4">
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

        <div className="pt-2 border-t border-chrome flex flex-wrap items-center justify-between gap-3">
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-2 flex-wrap">
              <span className="text-[13px] font-semibold">{t('settings.shellEngine')}</span>
              <span className="px-2 py-0.5 rounded-full bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-[10.5px] font-medium">
                {t('settings.restartRequired')}
              </span>
            </div>
            <p className="text-[11px] text-chrome-muted mt-0.5">{t('settings.shellEngineDesc')}</p>
          </div>
          <select
            aria-label={t('settings.shellEngine')}
            value={settings.shellEngine ?? 'aura-webview'}
            onChange={(e) =>
              updateSetting({ shellEngine: e.target.value as ShellEngine })
            }
            className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] text-chrome shrink-0"
          >
            <option value="aura-webview">{t('settings.shellEngineAura')}</option>
            <option value="native-d2d">{t('settings.shellEngineNativeD2d')}</option>
          </select>
        </div>
      </SettingCard>

      {/* Chrome Layout & Density */}
      <SettingCard title={t('settings.layout')}>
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
            className="px-2.5 py-1 rounded-lg bg-chrome-bg border border-chrome text-[12px] tabular-nums"
          >
            {[0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5].map((zf) => (
              <option key={zf} value={zf}>
                {Math.round(zf * 100)}%
              </option>
            ))}
          </select>
        </SettingRow>
      </SettingCard>

      {/* New Tab Page & Ambient Backdrop */}
      <SettingCard title={t('tabs.newTab')}>

        <div className="space-y-2 pb-2 border-b border-chrome">
          <div className="text-[12px] font-medium text-chrome-muted">
            {t('settings.ntpBackdrop')}
          </div>
          <div className={`grid gap-2 ${compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-4'}`}>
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
                  className={`flex flex-col items-center gap-1.5 p-2 rounded-xl border text-[11px] transition-colors ${
                    active
                      ? 'border-accent bg-accent-soft text-accent font-semibold'
                      : 'border-chrome bg-chrome-bg hover:bg-chrome-hover text-chrome-muted'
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
            <form onSubmit={handleApplyWallpaper} className="pt-3 border-t border-chrome space-y-2.5">
              <div className="flex items-center justify-between gap-2 flex-wrap">
                <label
                  htmlFor="settings-ntp-wallpaper-input"
                  className="inline-flex items-center gap-1.5 text-[12px] font-medium text-chrome"
                >
                  <ImageIcon className="w-3.5 h-3.5 text-accent" />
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
                    className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-chrome-bg border border-chrome hover:bg-chrome-hover text-[11px] font-medium text-chrome"
                  >
                    <Upload className="w-3 h-3 text-accent" />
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
                      className="inline-flex items-center gap-1 px-2 py-1 rounded-lg bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[11px] font-medium hover:opacity-90"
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
                  className="flex-1 min-w-0 px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] text-chrome outline-none focus:border-accent"
                />
                <button
                  type="submit"
                  disabled={trimmed.length > 0 && !validPreview}
                  className="px-3 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90 disabled:opacity-40 shrink-0"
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
                  className="relative h-20 rounded-xl border border-chrome overflow-hidden flex items-center justify-center"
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
