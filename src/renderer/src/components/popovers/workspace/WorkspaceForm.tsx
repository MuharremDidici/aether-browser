import React, { useContext, useState } from 'react';
import { Check } from 'lucide-react';
import { TAB_GROUP_COLORS } from '@shared/constants';
import type { TabGroupColor, ThemeMode, WorkspaceRouteMode } from '@shared/types';
import { SettingsCoreContext } from '../../../store/useBrowserStore';
import { tl } from '../../../i18n';
import {
  getContrastTextColor,
  getGroupColorHex,
  resolveScheduledTheme,
  resolveThemePolarity,
} from '../../../utils/theme';
import { Checkbox } from '../../Checkbox';
import { renderWorkspaceIcon } from '../../chrome/ToolbarPrimitives';
import { WorkspaceThemeOverrideFields } from './WorkspaceThemeOverrideFields';

const WORKSPACE_ICONS = [
  'globe',
  'briefcase',
  'book-open',
  'layers',
  'shield',
  'code',
  'home',
  'sparkles',
  'music',
  'gamepad',
] as const;

export const ROUTE_MODES: ReadonlyArray<{
  id: WorkspaceRouteMode;
  labelKey: string;
  fallbackLabel: string;
  disabled?: boolean;
}> = [
  { id: 'direct', labelKey: 'spaces.routeDirect', fallbackLabel: 'Direct' },
  { id: 'doh3-only', labelKey: 'spaces.routeDoh3', fallbackLabel: 'DoH3 Only' },
  { id: 'dpi-ech-bypass', labelKey: 'spaces.routeDpiEch', fallbackLabel: 'DPI / ECH Bypass' },
  { id: 'tor', labelKey: 'spaces.routeTor', fallbackLabel: 'Tor' },
  // 'wire-guard' intentionally omitted until implemented; kept in WorkspaceRouteMode type for backward compatibility.
  { id: 'custom-proxy', labelKey: 'spaces.routeCustomProxy', fallbackLabel: 'Custom Proxy' },
];

export const BIOMETRIC_AUTO_LOCK_OPTIONS = [0, 5, 15, 30, 60] as const;

export function formatBiometricAutoLockOption(
  minutes: number,
  t: (key: string, params?: Record<string, string | number>) => string
): string {
  if (minutes <= 0) {
    return tl(t, 'workspaces.biometricAutoLockOff', 'Off');
  }
  return `${minutes} ${t('common.min')}`;
}

export function formatRouteModeLabel(
  rm: (typeof ROUTE_MODES)[number],
  t: (key: string) => string
): string {
  return tl(t, rm.labelKey, rm.fallbackLabel);
}

interface WorkspaceFormProps {
  mode: 'create' | 'edit';
  heading: string;
  name: string;
  color: TabGroupColor;
  icon: string;
  isPrivate: boolean;
  strictIsolation: boolean;
  themeOverride: ThemeMode | '';
  accentOverride: string;
  routeMode?: WorkspaceRouteMode;
  biometricLockOnBlur?: boolean;
  biometricAutoLockMinutes?: number;
  submitLabel: string;
  getColorLabel: (color: TabGroupColor) => string;
  onNameChange: (value: string) => void;
  onColorChange: (value: TabGroupColor) => void;
  onIconChange: (value: string) => void;
  onIsPrivateChange?: (value: boolean) => void;
  onStrictIsolationChange: (value: boolean) => void;
  onThemeOverrideChange: (value: ThemeMode | '') => void;
  onAccentOverrideChange: (value: string) => void;
  onRouteModeChange?: (value: WorkspaceRouteMode) => void;
  onBiometricLockOnBlurChange?: (value: boolean) => void;
  onBiometricAutoLockMinutesChange?: (value: number) => void;
  onSubmit: (e: React.FormEvent) => void;
  onCancel: () => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const WorkspaceForm: React.FC<WorkspaceFormProps> = ({
  mode,
  heading,
  name,
  color,
  icon,
  isPrivate,
  strictIsolation,
  themeOverride,
  accentOverride,
  routeMode,
  biometricLockOnBlur,
  biometricAutoLockMinutes,
  submitLabel,
  getColorLabel,
  onNameChange,
  onColorChange,
  onIconChange,
  onIsPrivateChange,
  onStrictIsolationChange,
  onThemeOverrideChange,
  onAccentOverrideChange,
  onRouteModeChange,
  onBiometricLockOnBlurChange,
  onBiometricAutoLockMinutesChange,
  onSubmit,
  onCancel,
  t,
}) => {
  const settingsCtx = useContext(SettingsCoreContext);
  const settings = settingsCtx?.settings;
  const effectiveTheme =
    themeOverride ||
    (settings?.themeScheduleEnabled ? resolveScheduledTheme(settings) : settings?.theme ?? 'dark');
  const darkPolarity = Boolean(isPrivate) || resolveThemePolarity(effectiveTheme) === 'dark';
  const [invalidHex, setInvalidHex] = useState(false);

  return (
  <form
    onSubmit={(e) => {
      if (invalidHex) {
        e.preventDefault();
        return;
      }
      onSubmit(e);
    }}
    className="p-3 rounded-ae-lg bg-tonal-tile shadow-ae-rest ring-1 ring-[color-mix(in_srgb,var(--aether-tonal-indigo)_40%,transparent)] space-y-2.5"
  >
    <div className="aether-section-label text-tonal-indigo">{heading}</div>
    <input
      autoFocus
      aria-label={t('workspace.namePlaceholder')}
      value={name}
      onChange={(e) => onNameChange(e.target.value)}
      placeholder={t('workspace.namePlaceholder')}
      className="aether-input w-full px-2.5 py-1.5 text-caption"
    />
    <div className="flex items-center gap-1.5 flex-wrap">
      {(Object.keys(TAB_GROUP_COLORS) as TabGroupColor[]).map((c) => {
        const hex = getGroupColorHex(c, darkPolarity);
        const selected = color === c;
        const colorLabel = getColorLabel(c);
        return (
          <button
            key={c}
            type="button"
            aria-label={colorLabel}
            aria-pressed={selected}
            title={colorLabel}
            onClick={() => onColorChange(c)}
            className={`w-5 h-5 rounded-full flex items-center justify-center transition-transform ${
              selected
                ? 'ring-2 ring-[var(--aether-text)] scale-110'
                : 'opacity-85 hover:opacity-100'
            }`}
            style={{ backgroundColor: hex, color: getContrastTextColor(hex) }}
          >
            {selected && <Check className="w-3 h-3 stroke-[3]" />}
          </button>
        );
      })}
    </div>
    <div className="grid grid-cols-5 gap-1">
      {WORKSPACE_ICONS.map((ic) => (
        <button
          key={ic}
          type="button"
          aria-label={ic}
          aria-pressed={icon === ic}
          onClick={() => onIconChange(ic)}
          className={`h-8 rounded-ae-md flex items-center justify-center transition-colors ${
            icon === ic
              ? 'bg-tonal-indigo text-tonal-on-indigo shadow-ae-rest'
              : 'bg-tonal-surface text-chrome-muted hover:text-chrome'
          }`}
        >
          {renderWorkspaceIcon(ic, 'w-3.5 h-3.5')}
        </button>
      ))}
    </div>
    {mode === 'create' && onIsPrivateChange && (
      <Checkbox
        checked={isPrivate}
        onChange={onIsPrivateChange}
        label={t('workspace.privateSession')}
      />
    )}
    {!isPrivate && (
      <Checkbox
        checked={strictIsolation}
        onChange={onStrictIsolationChange}
        label={t('containers.strictIsolationLabel')}
        description={t('containers.strictIsolationHint')}
      />
    )}
    <WorkspaceThemeOverrideFields
      themeOverride={themeOverride}
      onThemeOverrideChange={onThemeOverrideChange}
      accentOverride={accentOverride}
      onAccentOverrideChange={onAccentOverrideChange}
      onInvalidHexChange={setInvalidHex}
    />
    {mode === 'edit' && routeMode !== undefined && onRouteModeChange && (
      <label className="block space-y-1">
        <span className="text-caption font-medium text-chrome-muted">
          {t('spaces.routeModeLabel')}
        </span>
        <select
          aria-label={t('spaces.routeModeLabel')}
          value={routeMode}
          onChange={(e) => onRouteModeChange(e.target.value as WorkspaceRouteMode)}
          className="aether-input w-full px-2.5 py-1.5 text-caption"
        >
          {ROUTE_MODES.map((rm) => (
            <option key={rm.id} value={rm.id} disabled={rm.disabled}>
              {formatRouteModeLabel(rm, t)}
            </option>
          ))}
        </select>
      </label>
    )}
    {mode === 'edit' &&
      biometricLockOnBlur !== undefined &&
      onBiometricLockOnBlurChange && (
        <Checkbox
          checked={biometricLockOnBlur}
          onChange={onBiometricLockOnBlurChange}
          label={t('spaces.lockOnBlur')}
        />
      )}
    {mode === 'edit' &&
      biometricAutoLockMinutes !== undefined &&
      onBiometricAutoLockMinutesChange && (
        <label className="block space-y-1">
          <span className="text-caption font-medium text-chrome-muted">
            {tl(
              t,
              'workspaces.biometricAutoLockMinutes',
              'Auto-lock after inactivity (minutes)'
            )}
          </span>
          <select
            aria-label={tl(
              t,
              'workspaces.biometricAutoLockMinutes',
              'Auto-lock after inactivity (minutes)'
            )}
            value={biometricAutoLockMinutes}
            onChange={(e) => onBiometricAutoLockMinutesChange(Number(e.target.value))}
            className="aether-input w-full px-2.5 py-1.5 text-caption"
          >
            {Array.from(
              new Set<number>([...BIOMETRIC_AUTO_LOCK_OPTIONS, Math.max(0, biometricAutoLockMinutes)])
            )
              .sort((a, b) => a - b)
              .map((mins) => (
                <option key={mins} value={mins}>
                  {formatBiometricAutoLockOption(mins, t)}
                </option>
              ))}
          </select>
        </label>
      )}
    <div className="flex gap-1.5 pt-0.5">
      <button
        type="submit"
        disabled={invalidHex}
        className={`inline-flex items-center justify-center gap-1.5 flex-1 py-1.5 rounded-ae-md bg-tonal-indigo text-tonal-on-indigo font-semibold hover:opacity-95 disabled:opacity-45 ${
          mode === 'edit' ? 'text-caption' : 'text-caption'
        }`}
      >
        {mode === 'edit' && <Check className="w-3.5 h-3.5" />}
        {submitLabel}
      </button>
      <button
        type="button"
        onClick={onCancel}
        className={`aether-btn-secondary px-3 py-1.5 rounded-ae-md ${
          mode === 'edit' ? 'text-caption' : 'text-caption'
        }`}
      >
        {t('common.cancel')}
      </button>
    </div>
  </form>
  );
};
