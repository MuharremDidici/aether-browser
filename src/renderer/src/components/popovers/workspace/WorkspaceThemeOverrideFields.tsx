import React, { useEffect, useState } from 'react';
import { Check, ChevronDown, ChevronRight, Palette } from 'lucide-react';
import type { ThemeMode } from '@shared/types';
import { useI18n } from '../../../i18n';
import {
  ACCENT_PRESETS,
  THEME_DEFINITIONS,
  getContrastTextColor,
  normalizeHexColor,
} from '../../../utils/theme';

interface WorkspaceThemeOverrideFieldsProps {
  themeOverride: ThemeMode | '';
  onThemeOverrideChange: (val: ThemeMode | '') => void;
  accentOverride: string;
  onAccentOverrideChange: (val: string) => void;
  onInvalidHexChange?: (invalid: boolean) => void;
}

export const WorkspaceThemeOverrideFields: React.FC<WorkspaceThemeOverrideFieldsProps> = ({
  themeOverride,
  onThemeOverrideChange,
  accentOverride,
  onAccentOverrideChange,
  onInvalidHexChange,
}) => {
  const { t } = useI18n();
  const [expanded, setExpanded] = useState(
    () => Boolean(themeOverride) || Boolean(accentOverride)
  );
  const [customHexInput, setCustomHexInput] = useState(
    () => normalizeHexColor(accentOverride) ?? ''
  );

  useEffect(() => {
    const normalized = normalizeHexColor(accentOverride);
    setCustomHexInput(normalized ?? '');
    onInvalidHexChange?.(false);
  }, [accentOverride, onInvalidHexChange]);

  const trimmedHex = customHexInput.trim();
  const normalizedHex = normalizeHexColor(trimmedHex);
  const isInvalidHex = trimmedHex.length > 0 && !normalizedHex;
  const pickerValue = normalizedHex ?? ACCENT_PRESETS[0]!.hex;
  const hasOverride = Boolean(themeOverride) || Boolean(accentOverride);

  useEffect(() => {
    onInvalidHexChange?.(isInvalidHex);
    return () => {
      onInvalidHexChange?.(false);
    };
  }, [isInvalidHex, onInvalidHexChange]);

  return (
    <div className="rounded-ae-lg bg-[color-mix(in_srgb,var(--aether-tonal-surface)_75%,transparent)] overflow-hidden">
      <button
        type="button"
        aria-expanded={expanded}
        onClick={() => setExpanded((v) => !v)}
        className="w-full flex items-center justify-between gap-2 px-2.5 py-2 text-micro font-medium text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors"
      >
        <span className="inline-flex items-center gap-1.5 min-w-0">
          <Palette className="w-3.5 h-3.5 text-accent shrink-0" />
          <span className="truncate">{t('workspace.appearanceSection')}</span>
          {hasOverride && <span className="w-1.5 h-1.5 rounded-full bg-accent shrink-0" />}
        </span>
        {expanded ? (
          <ChevronDown className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
        ) : (
          <ChevronRight className="w-3.5 h-3.5 text-chrome-muted shrink-0 rtl:rotate-180" />
        )}
      </button>

      {expanded && (
        <div className="px-2.5 pb-2.5 pt-2 border-t border-chrome space-y-2.5">
          <label className="block space-y-1">
            <span className="text-micro font-medium text-chrome-muted">
              {t('workspace.themeOverride')}
            </span>
            <select
              aria-label={t('workspace.themeOverride')}
              value={themeOverride}
              onChange={(e) => onThemeOverrideChange(e.target.value as ThemeMode | '')}
              className="aether-input w-full px-2.5 py-1.5 text-micro"
            >
              <option value="">{t('workspace.useGlobalTheme')}</option>
              {THEME_DEFINITIONS.map((th) => (
                <option key={th.id} value={th.id}>
                  {t(th.labelKey)}
                </option>
              ))}
            </select>
          </label>

          <div className="space-y-1.5">
            <span className="block text-micro font-medium text-chrome-muted">
              {t('workspace.accentOverride')}
            </span>
            <div className="flex items-center gap-1.5 flex-wrap">
              <button
                type="button"
                aria-pressed={accentOverride === ''}
                onClick={() => {
                  setCustomHexInput('');
                  onAccentOverrideChange('');
                }}
                className={`px-2 py-0.5 rounded-ae-sm border text-micro font-medium transition-colors ${
                  accentOverride === ''
                    ? 'border-accent bg-accent-soft text-accent'
                    : 'border-chrome bg-chrome-surface text-chrome-muted hover:text-chrome'
                }`}
              >
                {t('workspace.useGlobalAccent')}
              </button>
              {ACCENT_PRESETS.map((p) => {
                const selected = accentOverride === p.id;
                return (
                  <button
                    key={p.id}
                    type="button"
                    aria-label={p.label}
                    aria-pressed={selected}
                    title={p.label}
                    onClick={() => {
                      setCustomHexInput('');
                      onAccentOverrideChange(p.id);
                    }}
                    className={`w-6 h-6 min-w-6 min-h-6 rounded-full flex items-center justify-center transition-transform ${
                      selected
                        ? 'ring-2 ring-[var(--aether-text)] scale-110'
                        : 'opacity-85 hover:opacity-100'
                    }`}
                    style={{ backgroundColor: p.hex, color: getContrastTextColor(p.hex) }}
                  >
                    {selected && <Check className="w-3 h-3 stroke-[3]" />}
                  </button>
                );
              })}
            </div>

            <div className="pt-1 space-y-1">
              <div className="flex items-center gap-1.5">
                <label
                  className="relative flex items-center justify-center w-7 h-7 rounded-ae-md border border-chrome overflow-hidden cursor-pointer shrink-0"
                  title={t('workspace.customAccent')}
                >
                  <input
                    type="color"
                    aria-label={t('workspace.customAccent')}
                    value={pickerValue}
                    onChange={(e) => {
                      const norm = normalizeHexColor(e.target.value);
                      if (norm) {
                        setCustomHexInput(norm);
                        onAccentOverrideChange(norm);
                      }
                    }}
                    className="absolute inset-0 w-10 h-10 -translate-x-2 -translate-y-2 cursor-pointer border-0 p-0"
                  />
                </label>
                <input
                  type="text"
                  aria-label={t('workspace.customAccent')}
                  aria-invalid={isInvalidHex}
                  value={customHexInput}
                  onChange={(e) => {
                    const raw = e.target.value;
                    setCustomHexInput(raw);
                    const trimmed = raw.trim();
                    const norm = normalizeHexColor(raw);
                    if (norm && /^#?[0-9a-f]{6}$/i.test(trimmed)) {
                      onAccentOverrideChange(norm);
                      onInvalidHexChange?.(false);
                    } else if (!trimmed) {
                      onAccentOverrideChange('');
                      onInvalidHexChange?.(false);
                    } else {
                      // Avoid silently submitting the previous valid override when user typed invalid hex
                      onInvalidHexChange?.(true);
                    }
                  }}
                  onBlur={() => {
                    const norm = normalizeHexColor(customHexInput);
                    if (norm) {
                      setCustomHexInput(norm);
                      onAccentOverrideChange(norm);
                      onInvalidHexChange?.(false);
                    } else if (customHexInput.trim()) {
                      onInvalidHexChange?.(true);
                    }
                  }}
                  placeholder={t('workspace.customAccentPlaceholder')}
                  maxLength={7}
                  className="aether-input flex-1 min-w-0 px-2.5 py-1 text-micro font-mono"
                />
                {normalizedHex && (
                  <span
                    className="px-1.5 py-0.5 rounded-ae-sm text-micro font-mono font-semibold shrink-0"
                    style={{
                      backgroundColor: normalizedHex,
                      color: getContrastTextColor(normalizedHex),
                    }}
                  >
                    {normalizedHex}
                  </span>
                )}
              </div>
              {isInvalidHex && (
                <p className="text-micro text-[var(--aether-danger-fg)]">
                  {t('workspace.invalidHex')}
                </p>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
