import React from 'react';
import { FileSpreadsheet, Globe, KeyRound, Loader2, Lock, Trash2 } from 'lucide-react';
import type { DetectedBrowser, ImportResult } from '@shared/types';
import { useI18n } from '../../../i18n';
import { UNIVERSAL_IMPORT_SOURCES } from './aiConstants';

export const CsvPasswordsImportBox: React.FC<{
  csvInputRef: React.RefObject<HTMLInputElement | null>;
  showVaultLockedHint: boolean;
  vaultLockedForCsv: boolean;
  importingBrowserId: string | null;
  passwordsCsvName: string;
  passwordsCsvText: string;
  onUnlockVault: () => void;
  onCsvFileChange: (e: React.ChangeEvent<HTMLInputElement>) => void;
  onClearCsv: () => void;
  onImportCsv: () => void;
}> = ({
  csvInputRef,
  showVaultLockedHint,
  vaultLockedForCsv,
  importingBrowserId,
  passwordsCsvName,
  passwordsCsvText,
  onUnlockVault,
  onCsvFileChange,
  onClearCsv,
  onImportCsv,
}) => {
  const { t } = useI18n();

  return (
    <div className="p-3.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest space-y-2">
      <p className="text-micro text-chrome-muted">{t('importer.passwordsCsvHint')}</p>

      {showVaultLockedHint && (
        <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-ae-lg bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[var(--aether-warning-fg)] text-micro font-medium">
          <div className="flex items-center gap-2 min-w-0">
            <Lock className="w-3.5 h-3.5 shrink-0" />
            <span>{t('importer.vaultLockedHint')}</span>
          </div>
          <button
            type="button"
            onClick={onUnlockVault}
            className="px-2.5 py-1 rounded-ae-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-chrome text-micro font-semibold shrink-0"
          >
            {t('vault.unlockBtn')}
          </button>
        </div>
      )}

      <div className="flex flex-wrap items-center gap-2">
        <input
          ref={csvInputRef}
          type="file"
          accept=".csv,text/csv"
          disabled={vaultLockedForCsv}
          aria-label={t('importer.importCsvFile')}
          onChange={onCsvFileChange}
          className="hidden"
        />
        <button
          type="button"
          disabled={vaultLockedForCsv || importingBrowserId !== null}
          onClick={() => csvInputRef.current?.click()}
          className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-lg bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-micro font-medium disabled:opacity-50"
        >
          <FileSpreadsheet className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)]" />
          {t('importer.importCsvFile')}
        </button>
        {passwordsCsvName && (
          <span className="text-micro font-mono text-chrome truncate max-w-[220px]">
            {passwordsCsvName}
          </span>
        )}
        {(passwordsCsvText || passwordsCsvName) && (
          <button
            type="button"
            disabled={importingBrowserId !== null}
            onClick={onClearCsv}
            aria-label={t('common.clear')}
            className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-ae-lg bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-micro font-medium text-chrome-muted hover:text-chrome disabled:opacity-50"
          >
            <Trash2 className="w-3 h-3" />
            <span>{t('common.clear')}</span>
          </button>
        )}
        {passwordsCsvText.trim() && (
          <button
            type="button"
            disabled={importingBrowserId !== null || vaultLockedForCsv}
            onClick={onImportCsv}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-micro font-semibold hover:opacity-95 disabled:opacity-50"
          >
            {importingBrowserId === 'csv' ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
            ) : (
              <FileSpreadsheet className="w-3.5 h-3.5" />
            )}
            {importingBrowserId === 'csv'
              ? t('importer.importing')
              : `${t('importer.importBtn')} ${t('importer.csvTag')}`}
          </button>
        )}
      </div>
    </div>
  );
};

export const ImportResultBanner: React.FC<{ result: ImportResult }> = ({ result }) => {
  const { t } = useI18n();
  const hasErrors = Boolean(result.errors && result.errors.length > 0);
  const requiresCsv = Boolean(
    (result as ImportResult & { passwordsRequireCsv?: boolean }).passwordsRequireCsv
  );

  return (
    <div
      className={`p-3 rounded-ae-lg text-caption space-y-1 ${
        hasErrors
          ? 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]'
          : 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
      }`}
    >
      <div>
        {t('importer.summaryResult', {
          bookmarks: result.bookmarksImported,
          history: result.historyImported ?? 0,
          passwords: result.passwordsImported ?? 0,
        })}
      </div>
      {requiresCsv && <div className="text-micro opacity-90">{t('importer.passwordsNeedCsv')}</div>}
      {result.errors && result.errors.length > 0 && (
        <div className="text-micro font-medium">
          {t('importer.partialError', { error: result.errors.join(' · ') })}
        </div>
      )}
    </div>
  );
};

export const DetectedBrowsersList: React.FC<{
  browsers: DetectedBrowser[];
  importingBrowserId: string | null;
  canImportBrowser: boolean;
  onImport: (browserId: string) => void;
}> = ({ browsers, importingBrowserId, canImportBrowser, onImport }) => {
  const { t } = useI18n();

  if (browsers.length === 0) {
    return (
      <div className="py-8 text-center text-caption text-chrome-muted">
        {t('importer.noneFound')}
      </div>
    );
  }

  return (
    <div className="space-y-2">
      {browsers.map((b) => {
        const busy = importingBrowserId === b.id;
        return (
          <div
            key={`${b.id}-${b.profilePath}`}
            className="flex flex-wrap items-center justify-between gap-3 p-3.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest"
          >
            <div className="min-w-0 flex-1">
              <div className="text-body font-semibold flex items-center gap-2">
                <Globe className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
                <span className="truncate">{b.name}</span>
              </div>
              <div className="text-micro text-chrome-muted truncate">
                {t('importer.bookmarksCount', { count: b.bookmarkCountEstimate })}
                {b.hasHistory ? ` · ${b.historyCountEstimate} ${t('importer.history')}` : ''} ·{' '}
                {b.profilePath}
              </div>
            </div>
            <button
              type="button"
              disabled={busy || importingBrowserId !== null || !canImportBrowser}
              onClick={() => onImport(b.id)}
              className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold hover:opacity-95 disabled:opacity-50 shrink-0"
            >
              {busy ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
              ) : (
                <FileSpreadsheet className="w-3.5 h-3.5" />
              )}
              {busy ? t('importer.importing') : t('importer.importBtn')}
            </button>
          </div>
        );
      })}
    </div>
  );
};

export const UniversalSourcesGrid: React.FC<{
  importingBrowserId: string | null;
  canImportBrowser: boolean;
  vaultLocked?: boolean;
  onSelectSource: (sourceId: string, kind: 'browser' | 'vault') => void;
}> = ({ importingBrowserId, canImportBrowser, vaultLocked = false, onSelectSource }) => {
  const { t } = useI18n();

  return (
    <div className="pt-3 border-t border-[var(--aether-border)] space-y-2.5">
      <div className="text-micro font-semibold text-chrome-secondary">
        {t('importer.title')} · {t('importer.universalSources')}
      </div>
      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2.5">
        {UNIVERSAL_IMPORT_SOURCES.map((source) => {
          const busy = importingBrowserId === source.id;
          return (
            <div
              key={source.id}
              data-importer-source={source.id}
              className="flex items-center justify-between gap-2.5 p-3 rounded-ae-lg bg-tonal-tile shadow-ae-rest"
            >
              <div className="min-w-0 flex-1">
                <div className="text-caption font-semibold text-chrome flex items-center gap-1.5">
                  {source.kind === 'vault' ? (
                    <KeyRound className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)] shrink-0" />
                  ) : (
                    <Globe className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
                  )}
                  <span className="truncate">{source.name}</span>
                </div>
                <div className="text-micro text-chrome-muted truncate mt-0.5">
                  {t(source.summaryKey)}
                </div>
              </div>
              <button
                type="button"
                disabled={
                  busy ||
                  importingBrowserId !== null ||
                  (source.kind === 'browser' && !canImportBrowser) ||
                  (source.kind === 'vault' && vaultLocked)
                }
                onClick={() => onSelectSource(source.id, source.kind)}
                className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-ae-md bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-micro font-semibold text-chrome shrink-0 disabled:opacity-45"
              >
                {busy ? (
                  <Loader2 className="w-3 h-3 animate-spin motion-reduce:animate-none" />
                ) : (
                  <FileSpreadsheet className="w-3 h-3 text-[var(--aether-tonal-indigo)]" />
                )}
                <span>
                  {source.kind === 'vault'
                    ? t('importer.csvTag').replace(/[()]/g, '')
                    : t('importer.importBtn')}
                </span>
              </button>
            </div>
          );
        })}
      </div>
    </div>
  );
};
