import React from 'react';
import { useI18n } from '../../../i18n';
import type { SearchableSettingEntry, SettingsSection } from './settingsCatalog';

export const SettingsSearchResults: React.FC<{
  matchedSettings: SearchableSettingEntry[];
  section: SettingsSection;
  focusedSettingLabel: string;
  navLabelMap: Map<SettingsSection, string>;
  onClear: () => void;
  onJumpToMatch: (targetSection: SettingsSection, targetLabel: string) => void;
}> = ({
  matchedSettings,
  section,
  focusedSettingLabel,
  navLabelMap,
  onClear,
  onJumpToMatch,
}) => {
  const { t } = useI18n();

  return (
    <div
      role="region"
      aria-label={t('settings.searchPlaceholder')}
      className="rounded-ae-2xl bg-[var(--aether-tonal-surface-low)] border border-[var(--aether-border)] p-4 space-y-2.5"
    >
      <div className="flex items-center justify-between gap-2">
        <span className="text-micro font-semibold text-chrome-secondary">
          {matchedSettings.length > 0
            ? t('settings.searchMatchCount', { count: matchedSettings.length })
            : t('settings.searchNoMatches')}
        </span>
        <button
          type="button"
          onClick={onClear}
          className="text-micro font-medium text-chrome-muted hover:text-chrome transition-colors"
        >
          {t('common.clear')}
        </button>
      </div>
      {matchedSettings.length > 0 && (
        <div className="grid gap-1.5 sm:grid-cols-2">
          {matchedSettings.slice(0, 8).map((match) => (
            <button
              key={match.id}
              type="button"
              onClick={() => onJumpToMatch(match.section, match.label)}
              className={`flex items-start justify-between gap-2 px-3 py-2 rounded-ae-lg text-start transition-colors ${
                section === match.section && focusedSettingLabel === match.label
                  ? 'bg-tonal-tile ring-2 ring-[var(--aether-tonal-indigo)]'
                  : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest'
              }`}
            >
              <div className="min-w-0 flex-1">
                <div className="text-caption font-semibold text-chrome truncate">{match.label}</div>
                <div className="text-micro text-chrome-muted truncate">{match.description}</div>
              </div>
              <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-micro font-medium shrink-0">
                {navLabelMap.get(match.section)}
              </span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
};
