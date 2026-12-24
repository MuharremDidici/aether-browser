import React from 'react';
import { Check, Clock, Contrast, Palette, RotateCcw } from 'lucide-react';
import type { BrowserSettings, ThemeMode } from '@shared/types';
import {
  ACCENT_PRESETS,
  THEME_DEFINITIONS,
  applyThemeToDocument,
  getContrastTextColor,
  isDarkTheme,
  normalizeHexColor,
  resolveActiveAccent,
} from '../../../utils/theme';
import { ToggleSwitch } from '../../ToggleSwitch';
import { SettingCard } from '../SettingsPrimitives';

interface ThemePresetsCardProps {
  compact: boolean;
  settings: BrowserSettings;
  displayedTheme: ThemeMode;
  darkPolarity?: boolean;
  effectivePreviewAccentId: string;
  effectivePreviewCustomHex: string;
  ecoReduced: boolean;
  highContrast: boolean;
  workspaceTintHex?: string;
  isPrivateMode?: boolean;
  wsThemeOverride: ThemeMode | undefined;
  activeWsDisplayName: string;
  globalAccent: { id: string; hex: string; isCustom: boolean };
  hexInput: string;
  hexError: string;
  getPolarityLabel: (polarity: 'light' | 'dark' | 'system') => string;
  onUpdateSetting: (patch: Partial<BrowserSettings>, onRollback?: () => void) => void;
  onSelectPresetAccent: (id: string) => void;
  onApplyCustomHex: (raw: string, immediate: boolean) => void;
  onHexInputChange: (val: string) => void;
  onHexErrorChange: (val: string) => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const ThemePresetsCard: React.FC<ThemePresetsCardProps> = ({
  compact,
  settings,
  displayedTheme,
  darkPolarity,
  effectivePreviewAccentId,
  effectivePreviewCustomHex,
  ecoReduced,
  highContrast,
  workspaceTintHex,
  isPrivateMode,
  wsThemeOverride,
  activeWsDisplayName,
  globalAccent,
  hexInput,
  hexError,
  getPolarityLabel,
  onUpdateSetting,
  onSelectPresetAccent,
  onApplyCustomHex,
  onHexInputChange,
  onHexErrorChange,
  t,
}) => (
  <>
    <SettingCard
      title={t('settings.theme')}
      headerAction={
        <div className="flex items-center gap-1.5 flex-wrap">
          {wsThemeOverride && activeWsDisplayName && (
            <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-micro font-medium">
              {activeWsDisplayName} · {t('workspace.customThemeBadge')}
            </span>
          )}
          {!wsThemeOverride && settings.themeScheduleEnabled && (
            <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-micro font-medium">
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
              onClick={() => onUpdateSetting({ theme: th.id as ThemeMode })}
              className={`group flex flex-col gap-2 p-2.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-start transition-colors ${
                active
                  ? 'ring-2 ring-[var(--aether-tonal-indigo)]'
                  : 'hover:bg-[var(--aether-tonal-surface)]'
              }`}
            >
              <div
                className="w-full h-11 rounded-ae-md overflow-hidden flex border"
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
                      className="h-5 flex-1 rounded-ae-xs border"
                      style={{
                        backgroundColor: th.swatches.surface,
                        borderColor: th.swatches.border,
                      }}
                    />
                    <span
                      className="h-5 w-5 rounded-ae-xs"
                      style={{ backgroundColor: th.swatches.elevated }}
                    />
                  </div>
                )}
              </div>
              <div className="flex items-center justify-between gap-1 px-0.5">
                <div className="min-w-0 flex-1">
                  <div
                    className={`text-caption font-medium leading-tight truncate ${
                      active ? 'text-[var(--aether-tonal-indigo)] font-semibold' : 'text-chrome'
                    }`}
                  >
                    {t(th.labelKey)}
                  </div>
                  <div className="text-micro text-chrome-muted leading-tight mt-0.5 truncate">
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

    <div className="rounded-ae-2xl bg-[var(--aether-tonal-surface-low)] divide-y divide-[var(--aether-border)]">
      <div className="p-5 flex items-start justify-between gap-4">
        <div className="flex items-start gap-2.5 min-w-0">
          <Contrast className="w-4 h-4 text-[var(--aether-tonal-teal)] mt-0.5 shrink-0" />
          <div className="min-w-0">
            <div className="text-body font-semibold">{t('settings.highContrast')}</div>
            <p className="text-micro text-chrome-muted mt-0.5">
              {t('settings.highContrastDesc')}
            </p>
          </div>
        </div>
        <ToggleSwitch
          ariaLabel={t('settings.highContrast')}
          checked={highContrast}
          onChange={(v) => {
            const prevHighContrast = highContrast;
            applyThemeToDocument({
              theme: displayedTheme,
              accentId: effectivePreviewAccentId,
              ecoReducedMotion: ecoReduced,
              customAccentHex: effectivePreviewCustomHex,
              highContrast: v,
              workspaceTintHex,
              isPrivateMode,
              micaBackdrop: settings.micaBackdrop,
              studioPalette: settings.studioPalette,
            });
            onUpdateSetting({ highContrast: v }, () => {
              applyThemeToDocument({
                theme: displayedTheme,
                accentId: effectivePreviewAccentId,
                ecoReducedMotion: ecoReduced,
                customAccentHex: effectivePreviewCustomHex,
                highContrast: prevHighContrast,
                workspaceTintHex,
                isPrivateMode,
                micaBackdrop: settings.micaBackdrop,
                studioPalette: settings.studioPalette,
              });
            });
          }}
        />
      </div>

      <div className="p-5 space-y-3">
        <div className="flex items-start justify-between gap-4">
          <div className="flex items-start gap-2.5 min-w-0">
            <Clock className="w-4 h-4 text-[var(--aether-tonal-teal)] mt-0.5 shrink-0" />
            <div className="min-w-0">
              <div className="text-body font-semibold">{t('settings.themeSchedule')}</div>
              <p className="text-micro text-chrome-muted mt-0.5">
                {t('settings.themeScheduleDesc')}
              </p>
            </div>
          </div>
          <ToggleSwitch
            ariaLabel={t('settings.themeSchedule')}
            checked={Boolean(settings.themeScheduleEnabled)}
            onChange={(v) => onUpdateSetting({ themeScheduleEnabled: v })}
          />
        </div>

        {settings.themeScheduleEnabled && (
          <div
            className={`grid gap-3 pt-1 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}
          >
            <label className="block space-y-1">
              <span className="text-micro text-chrome-muted">
                {t('settings.themeScheduleLightStart')}
              </span>
              <input
                type="time"
                aria-label={t('settings.themeScheduleLightStart')}
                value={settings.themeScheduleLightStart || '07:00'}
                onChange={(e) => onUpdateSetting({ themeScheduleLightStart: e.target.value })}
                className="w-full px-3 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
              />
            </label>
            <label className="block space-y-1">
              <span className="text-micro text-chrome-muted">
                {t('settings.themeScheduleDarkStart')}
              </span>
              <input
                type="time"
                aria-label={t('settings.themeScheduleDarkStart')}
                value={settings.themeScheduleDarkStart || '20:00'}
                onChange={(e) => onUpdateSetting({ themeScheduleDarkStart: e.target.value })}
                className="w-full px-3 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
              />
            </label>
            <label className="block space-y-1">
              <span className="text-micro text-chrome-muted">
                {t('settings.themeScheduleDayTheme')}
              </span>
              <select
                aria-label={t('settings.themeScheduleDayTheme')}
                value={settings.themeScheduleLightTheme || 'light'}
                onChange={(e) =>
                  onUpdateSetting({ themeScheduleLightTheme: e.target.value as ThemeMode })
                }
                className="w-full px-3 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption"
              >
                <option value="light">{t('settings.themeLight')}</option>
                <option value="paper">{t('settings.themePaper')}</option>
              </select>
            </label>
            <label className="block space-y-1">
              <span className="text-micro text-chrome-muted">
                {t('settings.themeScheduleNightTheme')}
              </span>
              <select
                aria-label={t('settings.themeScheduleNightTheme')}
                value={settings.themeScheduleDarkTheme || 'dark'}
                onChange={(e) =>
                  onUpdateSetting({ themeScheduleDarkTheme: e.target.value as ThemeMode })
                }
                className="w-full px-3 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption"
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

    <SettingCard
      title={t('settings.accentColor')}
      headerAction={
        <span className="text-micro font-mono text-[var(--aether-tonal-teal)]">
          {globalAccent.hex}
        </span>
      }
    >
      <div className="flex items-center gap-3 flex-wrap">
        {ACCENT_PRESETS.map((p) => {
          const active = !globalAccent.isCustom && globalAccent.id === p.id;
          const resolvedDarkPolarity = darkPolarity ?? isDarkTheme(displayedTheme);
          const swatchHex = resolveActiveAccent(p.id, undefined, resolvedDarkPolarity).hex;
          const checkFg = getContrastTextColor(swatchHex);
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
              onClick={() => onSelectPresetAccent(p.id)}
              title={accentLabel}
              className="group flex flex-col items-center gap-1.5"
            >
              <span
                className={`flex items-center justify-center w-8 h-8 rounded-full transition-transform ${
                  active
                    ? 'ring-2 ring-offset-2 ring-offset-[var(--aether-surface)] ring-[var(--aether-text)] scale-105'
                    : 'hover:scale-105 opacity-90 hover:opacity-100'
                }`}
                style={{ backgroundColor: swatchHex, color: checkFg }}
              >
                {active && <Check className="w-4 h-4 stroke-[3]" />}
              </span>
              <span
                className={`text-micro ${active ? 'text-chrome font-semibold' : 'text-chrome-muted'}`}
              >
                {accentLabel}
              </span>
            </button>
          );
        })}
      </div>

      <div className="pt-3 border-t border-[var(--aether-border)] flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2.5">
          <Palette className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />
          <span className="text-caption font-medium">{t('settings.customAccent')}</span>
        </div>
        <div className="flex items-center gap-2 flex-wrap">
          <label className="relative flex items-center justify-center w-8 h-8 rounded-ae-md shadow-ae-rest overflow-hidden cursor-pointer shrink-0">
            <input
              type="color"
              aria-label={t('settings.customAccent')}
              value={globalAccent.hex}
              onChange={(e) => onApplyCustomHex(e.target.value, false)}
              className="absolute inset-0 w-12 h-12 -translate-x-2 -translate-y-2 cursor-pointer border-0 p-0"
            />
          </label>
          <input
            type="text"
            aria-label={t('settings.customAccentPlaceholder')}
            value={hexInput}
            onChange={(e) => {
              onHexInputChange(e.target.value);
              if (hexError) onHexErrorChange('');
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
                  onApplyCustomHex(normalized, true);
                }
              } else {
                onHexErrorChange(t('workspace.invalidHex'));
                onHexInputChange(globalAccent.hex);
              }
            }}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                if (normalizeHexColor(hexInput)) onApplyCustomHex(hexInput, true);
                else onHexErrorChange(t('workspace.invalidHex'));
              }
            }}
            placeholder="#6366f1"
            maxLength={7}
            className="w-24 px-2.5 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
          />
          <button
            type="button"
            data-skip-hex-blur="true"
            disabled={!normalizeHexColor(hexInput)}
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => onApplyCustomHex(hexInput, true)}
            className="aether-btn-primary px-3.5 py-1.5"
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
              onClick={() => onSelectPresetAccent('cobalt')}
              className="p-2 rounded-ae-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-chrome-muted hover:text-chrome"
            >
              <RotateCcw className="w-3.5 h-3.5" />
            </button>
          )}
        </div>
      </div>
      {hexError && (
        <p className="text-micro text-[var(--aether-danger-fg)] text-end">{hexError}</p>
      )}
    </SettingCard>
  </>
);
