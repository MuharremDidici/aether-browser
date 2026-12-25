import React from 'react';
import { Check, Search, Settings, X } from 'lucide-react';
import { useI18n } from '../../../i18n';
import type {
  SearchableSettingEntry,
  SettingsNavItem,
  SettingsSection,
} from './settingsCatalog';

export const SettingsNavSidebar: React.FC<{
  compact: boolean;
  section: SettingsSection;
  settingsSearch: string;
  justSaved: boolean;
  hasPendingUpdate: boolean;
  filteredNavItems: SettingsNavItem[];
  matchedSettings: SearchableSettingEntry[];
  sectionMatchCounts: Map<SettingsSection, number>;
  onSearchChange: (value: string) => void;
  onJumpToMatch: (targetSection: SettingsSection, targetLabel: string) => void;
  onSelectSection: (section: SettingsSection) => void;
}> = ({
  compact,
  section,
  settingsSearch,
  justSaved,
  hasPendingUpdate,
  filteredNavItems,
  matchedSettings,
  sectionMatchCounts,
  onSearchChange,
  onJumpToMatch,
  onSelectSection,
}) => {
  const { t } = useI18n();

  return (
    <nav
      aria-label={t('settings.title')}
      className={`${
        compact
          ? 'p-3 bg-[var(--aether-tonal-surface-low)] space-y-2.5 shrink-0'
          : 'w-full md:w-[244px] md:border-e md:border-chrome p-3.5 bg-[var(--aether-tonal-surface-low)] space-y-3 shrink-0 overflow-y-auto'
      }`}
    >
      {!compact && (
        <div className="hidden md:flex items-center justify-between gap-2 px-2 pb-2">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="w-8 h-8 rounded-ae-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center shrink-0">
              <Settings className="w-4 h-4" />
            </div>
            <span className="font-display text-subhead font-bold tracking-[-0.02em] truncate">
              {t('settings.title')}
            </span>
          </div>
          {justSaved && (
            <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono text-micro font-semibold shrink-0">
              <Check className="w-3 h-3" />
              {t('notes.saved')}
            </span>
          )}
        </div>
      )}

      {/* Settings Fuzzy Search Bar */}
      <div className="flex items-center gap-2 h-9 px-3 rounded-ae-lg bg-tonal-tile border border-transparent focus-within:border-accent focus-within:ring-2 focus-within:ring-accent/50 shadow-ae-rest">
        <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
        <input
          type="text"
          value={settingsSearch}
          onChange={(e) => onSearchChange(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && matchedSettings.length > 0) {
              e.preventDefault();
              const top = matchedSettings[0]!;
              onJumpToMatch(top.section, top.label);
            }
          }}
          placeholder={t('settings.searchPlaceholder')}
          aria-label={t('settings.searchPlaceholder')}
          className="flex-1 min-w-0 bg-transparent text-caption text-chrome focus-visible:outline-none placeholder:text-chrome-muted"
        />
        {settingsSearch && (
          <button
            type="button"
            aria-label={t('common.clear')}
            title={t('common.clear')}
            onClick={() => onSearchChange('')}
            className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-full hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome shrink-0"
          >
            <X className="w-3 h-3" />
          </button>
        )}
      </div>

      <div
        className={
          compact
            ? 'flex items-center gap-1 overflow-x-auto no-scrollbar pb-0.5'
            : 'flex md:block items-center gap-1 overflow-x-auto md:overflow-visible no-scrollbar pb-0.5 md:space-y-1 md:pt-0.5'
        }
      >
        {filteredNavItems.length === 0 ? (
          <div className="px-2 py-2 text-micro text-chrome-muted">{t('settings.noResults')}</div>
        ) : (
          filteredNavItems.map((item) => {
            const active = section === item.id;
            return (
              <button
                key={item.id}
                type="button"
                aria-current={active ? 'page' : undefined}
                onClick={() => onSelectSection(item.id)}
                className={`relative flex items-center gap-2.5 px-3 py-2 rounded-ae-lg text-caption font-medium shrink-0 transition-colors ${
                  compact
                    ? 'whitespace-nowrap'
                    : 'whitespace-nowrap md:whitespace-normal md:w-full md:text-start'
                } ${
                  active
                    ? 'bg-tonal-tile text-chrome font-semibold shadow-ae-rest'
                    : 'text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
                }`}
              >
                {active && !compact && (
                  <span
                    aria-hidden="true"
                    className="hidden md:block absolute start-1 top-2 bottom-2 w-[3px] rounded-full bg-[var(--aether-tonal-indigo)]"
                  />
                )}
                <span className={`shrink-0 ${active ? 'text-[var(--aether-tonal-indigo)]' : ''}`}>
                  {item.icon}
                </span>
                <span className={compact ? '' : 'md:flex-1 md:whitespace-normal leading-snug'}>
                  {item.label}
                </span>
                {settingsSearch.trim().length > 0 && (sectionMatchCounts.get(item.id) ?? 0) > 0 && (
                  <span className="px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono text-micro font-semibold tabular-nums shrink-0">
                    {sectionMatchCounts.get(item.id)}
                  </span>
                )}
                {item.id === 'about' && hasPendingUpdate && (
                  <span className="w-2 h-2 rounded-full bg-[var(--aether-tonal-teal)] shrink-0" />
                )}
              </button>
            );
          })
        )}
      </div>
    </nav>
  );
};
