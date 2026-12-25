import React, { useCallback, useEffect, useRef, useState } from 'react';
import { RefreshCw } from 'lucide-react';
import type { DetectedBrowser, ImportOptions, ImportResult } from '@shared/types';
import type { VaultStatus } from '@shared/security-types';
import { useApi, useBookmarks, useTabsActions, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { Checkbox } from '../Checkbox';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { SectionTitle, SettingCard } from './SettingsPrimitives';
import { AiPostureCard } from './ai-import/AiPostureCard';
import { AiProviderCard } from './ai-import/AiProviderCard';
import { AiPhase4Card } from './ai-import/AiPhase4Card';
import { SidebarAppsCard } from './ai-import/SidebarAppsCard';
import {
  CsvPasswordsImportBox,
  DetectedBrowsersList,
  ImportResultBanner,
  UniversalSourcesGrid,
} from './ai-import/BrowserImporterCards';

export const AiAssistantSection: React.FC<{
  compact?: boolean;
  onSettingSaved?: () => void;
}> = ({ compact = false, onSettingSaved }) => {
  const { t } = useI18n();

  return (
    <>
      <SectionTitle title={t('ai.title')} desc={t('settings.aiSubtitle')} />
      <AiPostureCard compact={compact} onSettingSaved={onSettingSaved} />
      <AiProviderCard compact={compact} onSettingSaved={onSettingSaved} />
      <AiPhase4Card compact={compact} />
      <SidebarAppsCard compact={compact} onSettingSaved={onSettingSaved} />
    </>
  );
};

export const BrowserImporterSection: React.FC = () => {
  const api = useApi();
  const { openInternalPage } = useTabsActions();
  const { showToast } = useToast();
  const { refreshBookmarks } = useBookmarks();
  const { t } = useI18n();

  const [detectedBrowsers, setDetectedBrowsers] = useState<DetectedBrowser[]>([]);
  const [detectingBrowsers, setDetectingBrowsers] = useState(false);
  const [importingBrowserId, setImportingBrowserId] = useState<string | null>(null);
  const [importBookmarks, setImportBookmarks] = useState(true);
  const [importHistory, setImportHistory] = useState(true);
  const [importPasswordsCsv, setImportPasswordsCsv] = useState(false);
  const [passwordsCsvText, setPasswordsCsvText] = useState('');
  const [passwordsCsvName, setPasswordsCsvName] = useState('');
  const [vaultStatus, setVaultStatus] = useState<VaultStatus | null>(null);
  const [lastImportResult, setLastImportResult] = useState<ImportResult | null>(null);
  const csvInputRef = useRef<HTMLInputElement>(null);
  const pendingCsvClickRef = useRef(false);

  const refreshVaultStatus = useCallback(async () => {
    try {
      const st = await api.vault.getStatus();
      setVaultStatus(st);
    } catch (err) {
      logIgnoredError('AiImportSection.refreshVaultStatus', err);
      setVaultStatus(null);
    }
  }, [api]);

  const detectBrowsers = useCallback(async () => {
    setDetectingBrowsers(true);
    try {
      const found = await api.importer.detect();
      setDetectedBrowsers(found);
    } catch (err) {
      logIgnoredError('AiImportSection.detectBrowsers', err);
      setDetectedBrowsers([]);
    } finally {
      setDetectingBrowsers(false);
    }
  }, [api]);

  useEffect(() => {
    void detectBrowsers();
    void refreshVaultStatus();
    const unsub = api.on.vaultStatus((nextStatus) => {
      setVaultStatus(nextStatus);
    });
    return () => {
      unsub();
    };
  }, [api, detectBrowsers, refreshVaultStatus]);

  useEffect(() => {
    return () => {
      setPasswordsCsvText('');
      setPasswordsCsvName('');
    };
  }, []);

  useEffect(() => {
    if (!importPasswordsCsv) return;
    void refreshVaultStatus();
    const onFocus = () => void refreshVaultStatus();
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, [importPasswordsCsv, refreshVaultStatus]);

  const vaultLockedKnown =
    vaultStatus !== null && (!vaultStatus.initialized || !vaultStatus.unlocked);
  const vaultLockedForCsv =
    importPasswordsCsv && (vaultStatus === null || vaultLockedKnown);
  const showVaultLockedHint = importPasswordsCsv && vaultLockedKnown;

  useEffect(() => {
    if (vaultLockedForCsv) {
      setPasswordsCsvText('');
      setPasswordsCsvName('');
      pendingCsvClickRef.current = false;
    }
  }, [vaultLockedForCsv]);

  useEffect(() => {
    if (!importPasswordsCsv || vaultLockedForCsv || !pendingCsvClickRef.current) return;
    if (csvInputRef.current) {
      pendingCsvClickRef.current = false;
      csvInputRef.current.click();
    }
  }, [importPasswordsCsv, vaultLockedForCsv]);

  const MAX_CSV_FILE_BYTES = 10 * 1024 * 1024;

  const handleCsvFileChange = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file || vaultLockedForCsv) {
      e.target.value = '';
      return;
    }
    try {
      if (file.size > MAX_CSV_FILE_BYTES) {
        showToast(`${t('common.actionFailed')} (max 10 MB)`, 'error');
        return;
      }
      const text = await file.text();
      setPasswordsCsvText(text);
      setPasswordsCsvName(file.name);
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      e.target.value = '';
    }
  };

  const buildImportOptions = (csvOnly = false): ImportOptions => ({
    bookmarks: csvOnly ? false : importBookmarks,
    history: csvOnly ? false : importHistory,
    passwords: csvOnly && importPasswordsCsv && Boolean(passwordsCsvText.trim()),
    passwordsCsv:
      csvOnly && importPasswordsCsv && passwordsCsvText.trim() ? passwordsCsvText : undefined,
  });

  const handleRunImport = async (browserId: string, csvOnly = false) => {
    setImportingBrowserId(browserId);
    try {
      const res = await api.importer.run(browserId, buildImportOptions(csvOnly));
      setLastImportResult(res);
      if (csvOnly) {
        setPasswordsCsvText('');
        setPasswordsCsvName('');
      }
      await refreshBookmarks();
      if (res.errors && res.errors.length > 0) {
        showToast(t('importer.partialError', { error: res.errors[0] ?? '' }), 'error');
      } else {
        showToast(
          t('importer.summaryResult', {
            bookmarks: res.bookmarksImported,
            history: res.historyImported ?? 0,
            passwords: res.passwordsImported ?? 0,
          }),
          'success'
        );
      }
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    } finally {
      setImportingBrowserId(null);
    }
  };

  const handleClearCsv = () => {
    setPasswordsCsvText('');
    setPasswordsCsvName('');
    if (csvInputRef.current) {
      csvInputRef.current.value = '';
    }
  };

  const handleSelectUniversalSource = (sourceId: string, kind: 'browser' | 'vault') => {
    if (kind === 'vault') {
      if (vaultLockedKnown) return;
      if (passwordsCsvText.trim() && !vaultLockedForCsv) {
        void handleRunImport(sourceId, true);
        return;
      }
      if (!importPasswordsCsv) {
        pendingCsvClickRef.current = true;
        setImportPasswordsCsv(true);
      } else if (csvInputRef.current && !vaultLockedForCsv) {
        csvInputRef.current.click();
      }
    } else {
      void handleRunImport(sourceId, false);
    }
  };

  const canImportBrowser = importBookmarks || importHistory;

  return (
    <>
      <SectionTitle title={t('importer.title')} desc={t('importer.desc')} />

      <SettingCard title={t('importer.title')}>
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="space-y-2.5 flex-1 min-w-[220px]">
            <div className="flex flex-wrap items-center gap-4">
              <Checkbox
                checked={importBookmarks}
                onChange={setImportBookmarks}
                label={t('importer.bookmarks')}
              />
              <Checkbox
                checked={importHistory}
                onChange={setImportHistory}
                label={t('importer.history')}
              />
              <Checkbox
                checked={importPasswordsCsv}
                onChange={(checked) => {
                  setImportPasswordsCsv(checked);
                  if (!checked) {
                    setPasswordsCsvText('');
                    setPasswordsCsvName('');
                  }
                }}
                label={t('importer.passwordsCsv')}
              />
            </div>

            {importPasswordsCsv && (
              <CsvPasswordsImportBox
                csvInputRef={csvInputRef}
                showVaultLockedHint={showVaultLockedHint}
                vaultLockedForCsv={vaultLockedForCsv}
                importingBrowserId={importingBrowserId}
                passwordsCsvName={passwordsCsvName}
                passwordsCsvText={passwordsCsvText}
                onUnlockVault={() => void openInternalPage('vault')}
                onCsvFileChange={(e) => void handleCsvFileChange(e)}
                onClearCsv={handleClearCsv}
                onImportCsv={() => void handleRunImport('csv', true)}
              />
            )}
          </div>

          <button
            type="button"
            disabled={detectingBrowsers}
            onClick={() => void detectBrowsers()}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-caption font-medium disabled:opacity-50 shrink-0"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${detectingBrowsers ? 'animate-spin motion-reduce:animate-none' : ''}`} />
            {t('importer.detectBtn')}
          </button>
        </div>

        {lastImportResult && <ImportResultBanner result={lastImportResult} />}

        <DetectedBrowsersList
          browsers={detectedBrowsers}
          importingBrowserId={importingBrowserId}
          canImportBrowser={canImportBrowser}
          onImport={(browserId) => void handleRunImport(browserId, false)}
        />

        <UniversalSourcesGrid
          importingBrowserId={importingBrowserId}
          canImportBrowser={canImportBrowser}
          vaultLocked={vaultLockedKnown}
          onSelectSource={handleSelectUniversalSource}
        />
      </SettingCard>
    </>
  );
};
