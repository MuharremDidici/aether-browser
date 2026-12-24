import React from 'react';
import { ChevronDown, ChevronRight, Download, Upload } from 'lucide-react';
import type { SyncStatus } from '@shared/security-types';
import { useI18n } from '../../../i18n';
import { ToggleSwitch } from '../../ToggleSwitch';
import { SettingCard, SettingRow } from '../SettingsPrimitives';
import type { ExtendedSyncCollectionsConfig } from './syncConstants';

export const SyncAdvancedSection: React.FC<{
  advancedOpen: boolean;
  status: SyncStatus;
  bundlePassphrase: string;
  busyAction: string | null;
  onToggleOpen: () => void;
  onToggleCollection: (key: keyof ExtendedSyncCollectionsConfig, enabled: boolean) => void;
  onBundlePassphraseChange: (value: string) => void;
  onExportBundle: () => void;
  onImportBundle: () => void;
}> = ({
  advancedOpen,
  status,
  bundlePassphrase,
  busyAction,
  onToggleOpen,
  onToggleCollection,
  onBundlePassphraseChange,
  onExportBundle,
  onImportBundle,
}) => {
  const { t } = useI18n();
  const extendedCollections = status.collections as ExtendedSyncCollectionsConfig;

  return (
    <div className="space-y-3">
      <button
        type="button"
        aria-expanded={advancedOpen}
        aria-controls="sync-advanced-panel"
        onClick={onToggleOpen}
        className="w-full flex items-center justify-between gap-2 px-4 py-3 rounded-ae-lg bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-caption font-medium text-chrome-secondary hover:text-chrome transition-colors"
      >
        <span className="inline-flex items-center gap-2">
          {advancedOpen ? (
            <ChevronDown className="w-4 h-4" />
          ) : (
            <ChevronRight className="w-4 h-4 rtl:rotate-180" />
          )}
          {t('sync.advancedToggle')}
        </span>
      </button>

      {advancedOpen && (
        <div id="sync-advanced-panel" className="space-y-4">
          <SettingCard
            title={t('sync.collectionsCardTitle')}
            description={t('sync.collectionsCardDesc')}
            badge={
              <span className="text-micro font-mono px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]">
                {t('sync.privacyBadge')}
              </span>
            }
          >
            <div className="divide-y divide-[var(--aether-border)]">
              <SettingRow label={t('sync.colBookmarks')} description={t('sync.colBookmarksDesc')}>
                <ToggleSwitch
                  checked={status.collections.bookmarks}
                  onChange={(val) => onToggleCollection('bookmarks', val)}
                  ariaLabel={t('sync.colBookmarks')}
                />
              </SettingRow>
              <SettingRow label={t('sync.colSettings')} description={t('sync.colSettingsDesc')}>
                <ToggleSwitch
                  checked={status.collections.settings}
                  onChange={(val) => onToggleCollection('settings', val)}
                  ariaLabel={t('sync.colSettings')}
                />
              </SettingRow>
              <SettingRow label={t('sync.colWorkspaces')} description={t('sync.colWorkspacesDesc')}>
                <ToggleSwitch
                  checked={status.collections.workspaces}
                  onChange={(val) => onToggleCollection('workspaces', val)}
                  ariaLabel={t('sync.colWorkspaces')}
                />
              </SettingRow>
              <SettingRow
                label={t('sync.colReadingList')}
                description={t('sync.colReadingListDesc')}
              >
                <ToggleSwitch
                  checked={status.collections.readingList}
                  onChange={(val) => onToggleCollection('readingList', val)}
                  ariaLabel={t('sync.colReadingList')}
                />
              </SettingRow>
              <SettingRow label={t('sync.scopeHistory')}>
                <ToggleSwitch
                  checked={Boolean(extendedCollections.history)}
                  onChange={(val) => onToggleCollection('history', val)}
                  ariaLabel={t('sync.scopeHistory')}
                />
              </SettingRow>
              <SettingRow label={t('sync.scopeOpenTabs')}>
                <ToggleSwitch
                  checked={Boolean(extendedCollections.openTabs)}
                  onChange={(val) => onToggleCollection('openTabs', val)}
                  ariaLabel={t('sync.scopeOpenTabs')}
                />
              </SettingRow>
              <SettingRow label={t('sync.scopeVault')}>
                <ToggleSwitch
                  checked={Boolean(extendedCollections.vault)}
                  onChange={(val) => onToggleCollection('vault', val)}
                  ariaLabel={t('sync.scopeVault')}
                />
              </SettingRow>
            </div>
          </SettingCard>

          <SettingCard title={t('sync.bundleCardTitle')} description={t('sync.bundleCardDesc')}>
            <label className="block space-y-1">
              <span className="text-micro font-medium text-chrome-secondary">
                {t('sync.bundlePassphraseLabel')}
              </span>
              <input
                type="password"
                autoComplete="new-password"
                value={bundlePassphrase}
                onChange={(e) => onBundlePassphraseChange(e.target.value)}
                placeholder={t('sync.bundlePassphrasePlaceholder')}
                aria-label={t('sync.bundlePassphraseLabel')}
                className="w-full px-3 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
              />
            </label>
            <div className="flex flex-wrap gap-2">
              <button
                type="button"
                onClick={onExportBundle}
                disabled={busyAction !== null}
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold hover:opacity-95 disabled:opacity-50"
              >
                <Upload className="w-3.5 h-3.5" />
                {t('sync.exportBundleBtn')}
              </button>
              <button
                type="button"
                onClick={onImportBundle}
                disabled={busyAction !== null}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-caption font-medium text-chrome transition-colors disabled:opacity-50"
              >
                <Download className="w-3.5 h-3.5" />
                {t('sync.importBundleBtn')}
              </button>
            </div>
          </SettingCard>
        </div>
      )}
    </div>
  );
};
