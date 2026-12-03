import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  Download,
  Eye,
  EyeOff,
  FileSpreadsheet,
  Globe,
  Lock,
  PanelLeft,
  Plus,
  RefreshCw,
  Save,
  Trash2,
} from 'lucide-react';
import { DEFAULT_SIDEBAR_APPS } from '@shared/constants';
import type { DetectedBrowser, ImportOptions, ImportResult, SidebarApp } from '@shared/types';
import type { VaultStatus } from '@shared/security-types';
import { useBookmarks, useSettings, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { ToggleSwitch } from '../ToggleSwitch';
import { SectionTitle, SettingCard } from './SettingsPrimitives';

const AI_PROVIDER_DEFAULTS: Record<string, { endpoint: string; model: string }> = {
  ollama: { endpoint: 'http://127.0.0.1:11434', model: 'llama3.2' },
  openai: { endpoint: 'https://api.openai.com/v1', model: 'gpt-4o-mini' },
  anthropic: { endpoint: 'https://api.anthropic.com/v1', model: 'claude-3-5-sonnet-latest' },
  custom: { endpoint: '', model: '' },
};

export const AiAssistantSection: React.FC = () => {
  const { api, settings } = useSettings();
  const { showToast } = useToast();
  const { t } = useI18n();

  const sidebarApps: SidebarApp[] = settings.sidebarApps ?? DEFAULT_SIDEBAR_APPS;
  const defaultSidebarIds = new Set(DEFAULT_SIDEBAR_APPS.map((a) => a.id));

  const [aiProvider, setAiProvider] = useState(settings.aiProvider || 'ollama');
  const [aiEndpoint, setAiEndpoint] = useState(settings.aiEndpoint || 'http://127.0.0.1:11434');
  const [aiModel, setAiModel] = useState(settings.aiModel || 'llama3.2');
  const [aiApiKey, setAiApiKey] = useState(settings.aiApiKey || '');
  const [showApiKey, setShowApiKey] = useState(false);

  const [appName, setAppName] = useState('');
  const [appUrl, setAppUrl] = useState('');

  useEffect(() => {
    setAiProvider(settings.aiProvider || 'ollama');
    setAiEndpoint(settings.aiEndpoint || '');
    setAiModel(settings.aiModel || '');
    setAiApiKey(settings.aiApiKey || '');
  }, [settings.aiProvider, settings.aiEndpoint, settings.aiModel, settings.aiApiKey]);

  const handleProviderChange = (nextProvider: string) => {
    setAiProvider(nextProvider);
    const preset = AI_PROVIDER_DEFAULTS[nextProvider];
    if (preset) {
      const isKnownDefaultEndpoint =
        !aiEndpoint.trim() ||
        Object.values(AI_PROVIDER_DEFAULTS).some((d) => d.endpoint && d.endpoint === aiEndpoint);
      if (isKnownDefaultEndpoint && preset.endpoint) {
        setAiEndpoint(preset.endpoint);
      }
      const isKnownDefaultModel =
        !aiModel.trim() ||
        Object.values(AI_PROVIDER_DEFAULTS).some((d) => d.model && d.model === aiModel);
      if (isKnownDefaultModel && preset.model) {
        setAiModel(preset.model);
      }
    }
  };

  const handleSaveAiConfig = async (e: React.FormEvent) => {
    e.preventDefault();
    try {
      await api.settings.update({
        aiProvider,
        aiEndpoint: aiEndpoint.trim(),
        aiModel: aiModel.trim(),
        aiApiKey: aiApiKey.trim(),
      });
      showToast(`${t('ai.title')} — ${t('common.save')}`, 'success');
    } catch {
      showToast(t('ai.title'), 'info');
    }
  };

  const handleToggleSidebarApp = async (id: string, enabled: boolean) => {
    const next = sidebarApps.map((a) => (a.id === id ? { ...a, enabled } : a));
    await api.settings.update({ sidebarApps: next });
  };

  const handleAddSidebarApp = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = appName.trim();
    let url = appUrl.trim();
    if (!name || !url) return;
    if (!/^https?:\/\//i.test(url)) url = `https://${url}`;
    const next: SidebarApp[] = [
      ...sidebarApps,
      { id: `app-${Date.now()}`, name, url, icon: 'globe', enabled: true },
    ];
    await api.settings.update({ sidebarApps: next });
    setAppName('');
    setAppUrl('');
    showToast(`${t('sidebarApps.title')}: ${name}`, 'success');
  };

  const handleDeleteSidebarApp = async (id: string) => {
    const next = sidebarApps.filter((a) => a.id !== id);
    await api.settings.update({ sidebarApps: next });
  };

  return (
    <>
      <SectionTitle title={t('ai.title')} desc={t('settings.aiSubtitle')} />

      <SettingCard title={t('ai.provider')}>
        <form onSubmit={handleSaveAiConfig} className="space-y-3">
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            {[
              { id: 'ollama', label: t('ai.providerOllama') },
              { id: 'openai', label: t('ai.providerOpenAi') },
              { id: 'anthropic', label: t('ai.providerAnthropic') },
              { id: 'custom', label: t('doh.custom') },
            ].map((prov) => (
              <button
                key={prov.id}
                type="button"
                onClick={() => handleProviderChange(prov.id)}
                className={`px-3 py-2 rounded-xl border text-[12px] font-medium text-left transition-colors ${
                  aiProvider === prov.id
                    ? 'border-accent bg-accent-soft text-accent'
                    : 'border-chrome bg-chrome-bg hover:bg-chrome-hover'
                }`}
              >
                {prov.label}
              </button>
            ))}
          </div>

          <div className="space-y-2.5 pt-1">
            <label className="block space-y-1">
              <span className="text-[11px] text-chrome-muted">{t('ai.endpoint')}</span>
              <input
                value={aiEndpoint}
                onChange={(e) => setAiEndpoint(e.target.value)}
                placeholder="http://127.0.0.1:11434"
                className="w-full px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
              />
            </label>
            <label className="block space-y-1">
              <span className="text-[11px] text-chrome-muted">{t('ai.model')}</span>
              <input
                value={aiModel}
                onChange={(e) => setAiModel(e.target.value)}
                placeholder="llama3.2"
                className="w-full px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
              />
            </label>
            <label className="block space-y-1">
              <span className="text-[11px] text-chrome-muted">{t('ai.apiKey')}</span>
              <div className="flex gap-1.5">
                <input
                  type={showApiKey ? 'text' : 'password'}
                  value={aiApiKey}
                  onChange={(e) => setAiApiKey(e.target.value)}
                  placeholder={aiProvider === 'ollama' ? '—' : 'sk-...'}
                  className="flex-1 px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
                />
                <button
                  type="button"
                  aria-label={t('ai.apiKey')}
                  onClick={() => setShowApiKey((v) => !v)}
                  className="p-2 rounded-lg bg-chrome-bg border border-chrome text-chrome-muted hover:text-chrome"
                >
                  {showApiKey ? (
                    <EyeOff className="w-3.5 h-3.5" />
                  ) : (
                    <Eye className="w-3.5 h-3.5" />
                  )}
                </button>
              </div>
            </label>
          </div>

          <div className="flex justify-end pt-1">
            <button
              type="submit"
              className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90"
            >
              <Save className="w-3.5 h-3.5" />
              {t('common.save')}
            </button>
          </div>
        </form>
      </SettingCard>

      {/* Sidebar Apps Manager */}
      <SettingCard title={t('sidebarApps.title')}>
        <p className="text-[12px] text-chrome-muted -mt-1">{t('sidebarApps.desc')}</p>
        <div className="space-y-2">
          {sidebarApps.map((app) => (
            <div
              key={app.id}
              className="flex items-center justify-between gap-3 px-3 py-2 rounded-xl bg-chrome-bg border border-chrome"
            >
              <div className="min-w-0 flex-1">
                <div className="text-[12px] font-semibold truncate flex items-center gap-1.5">
                  <PanelLeft className="w-3.5 h-3.5 text-accent shrink-0" />
                  {app.name}
                </div>
                <div className="text-[11px] text-chrome-muted truncate">{app.url}</div>
              </div>
              <div className="flex items-center gap-2 shrink-0">
                {!defaultSidebarIds.has(app.id) && (
                  <button
                    type="button"
                    aria-label={`${t('common.delete')} ${app.name}`}
                    onClick={() => handleDeleteSidebarApp(app.id)}
                    className="p-1 rounded hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                )}
                <ToggleSwitch
                  ariaLabel={app.name}
                  checked={app.enabled}
                  onChange={(v) => handleToggleSidebarApp(app.id, v)}
                />
              </div>
            </div>
          ))}
        </div>

        <form onSubmit={handleAddSidebarApp} className="pt-2 border-t border-chrome space-y-2">
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            <input
              required
              value={appName}
              onChange={(e) => setAppName(e.target.value)}
              placeholder={t('newtab.siteNamePlaceholder')}
              className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
            />
            <input
              required
              value={appUrl}
              onChange={(e) => setAppUrl(e.target.value)}
              placeholder="https://..."
              className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
            />
          </div>
          <button
            type="submit"
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[12px] font-medium"
          >
            <Plus className="w-3.5 h-3.5" />
            {t('sidebarApps.addCustom')}
          </button>
        </form>
      </SettingCard>
    </>
  );
};

export const BrowserImporterSection: React.FC = () => {
  const { api } = useSettings();
  const { showToast } = useToast();
  const { refreshBookmarks } = useBookmarks();
  const { t } = useI18n();

  const [detectedBrowsers, setDetectedBrowsers] = useState<DetectedBrowser[]>([]);
  const [detectingBrowsers, setDetectingBrowsers] = useState(false);
  const [importingBrowserId, setImportingBrowserId] = useState<string | null>(null);
  const [importBookmarks, setImportBookmarks] = useState(true);
  const [importHistory, setImportHistory] = useState(false);
  const [importPasswordsCsv, setImportPasswordsCsv] = useState(false);
  const [passwordsCsvText, setPasswordsCsvText] = useState('');
  const [passwordsCsvName, setPasswordsCsvName] = useState('');
  const [vaultStatus, setVaultStatus] = useState<VaultStatus | null>(null);
  const [lastImportResult, setLastImportResult] = useState<ImportResult | null>(null);
  const csvInputRef = useRef<HTMLInputElement>(null);

  const refreshVaultStatus = useCallback(async () => {
    try {
      const st = await api.vault.getStatus();
      setVaultStatus(st);
    } catch {
      setVaultStatus(null);
    }
  }, [api]);

  const detectBrowsers = useCallback(async () => {
    setDetectingBrowsers(true);
    try {
      const found = await api.importer.detect();
      setDetectedBrowsers(found);
    } catch {
      setDetectedBrowsers([]);
    } finally {
      setDetectingBrowsers(false);
    }
  }, [api]);

  useEffect(() => {
    void detectBrowsers();
    void refreshVaultStatus();
  }, [detectBrowsers, refreshVaultStatus]);

  useEffect(() => {
    if (importPasswordsCsv) {
      void refreshVaultStatus();
    }
  }, [importPasswordsCsv, refreshVaultStatus]);

  const handleCsvFileChange = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      setPasswordsCsvText(text);
      setPasswordsCsvName(file.name);
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const buildImportOptions = (): ImportOptions => ({
    bookmarks: importBookmarks,
    history: importHistory,
    passwords: importPasswordsCsv && Boolean(passwordsCsvText.trim()),
    passwordsCsv:
      importPasswordsCsv && passwordsCsvText.trim() ? passwordsCsvText : undefined,
  });

  const handleRunImport = async (browserId: string) => {
    setImportingBrowserId(browserId);
    try {
      const res = await api.importer.run(browserId, buildImportOptions());
      setLastImportResult(res);
      await refreshBookmarks();
      showToast(
        t('importer.summaryResult', {
          bookmarks: res.bookmarksImported,
          history: res.historyImported ?? 0,
          passwords: res.passwordsImported ?? 0,
        }),
        'success'
      );
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('importer.title'), 'info');
    } finally {
      setImportingBrowserId(null);
    }
  };

  const vaultLockedForCsv =
    importPasswordsCsv && vaultStatus !== null && (!vaultStatus.initialized || !vaultStatus.unlocked);
  const canImportAny =
    importBookmarks ||
    importHistory ||
    (importPasswordsCsv && Boolean(passwordsCsvText.trim()) && !vaultLockedForCsv);

  return (
    <>
      <SectionTitle title={t('importer.title')} desc={t('importer.desc')} />

      <SettingCard title={t('importer.title')}>
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="space-y-2 flex-1 min-w-[220px]">
            <div className="flex flex-wrap items-center gap-4">
              <label className="flex items-center gap-1.5 text-[12px] cursor-pointer">
                <input
                  type="checkbox"
                  checked={importBookmarks}
                  onChange={(e) => setImportBookmarks(e.target.checked)}
                  className="accent-[var(--aether-accent)]"
                />
                <span>{t('importer.bookmarks')}</span>
              </label>
              <label className="flex items-center gap-1.5 text-[12px] cursor-pointer">
                <input
                  type="checkbox"
                  checked={importHistory}
                  onChange={(e) => setImportHistory(e.target.checked)}
                  className="accent-[var(--aether-accent)]"
                />
                <span>{t('importer.history')}</span>
              </label>
              <label className="flex items-center gap-1.5 text-[12px] cursor-pointer">
                <input
                  type="checkbox"
                  checked={importPasswordsCsv}
                  onChange={(e) => setImportPasswordsCsv(e.target.checked)}
                  className="accent-[var(--aether-accent)]"
                />
                <span>{t('importer.passwordsCsv')}</span>
              </label>
            </div>

            {importPasswordsCsv && (
              <div className="p-3 rounded-xl bg-chrome-bg border border-chrome space-y-2">
                <p className="text-[11px] text-chrome-muted">{t('importer.passwordsCsvHint')}</p>

                {vaultLockedForCsv && (
                  <div className="flex items-center gap-2 px-2.5 py-1.5 rounded-lg bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-[11px] font-medium">
                    <Lock className="w-3.5 h-3.5 shrink-0" />
                    <span>{t('importer.vaultLockedHint')}</span>
                  </div>
                )}

                <div className="flex flex-wrap items-center gap-2">
                  <input
                    ref={csvInputRef}
                    type="file"
                    accept=".csv,text/csv"
                    onChange={(e) => void handleCsvFileChange(e)}
                    className="hidden"
                  />
                  <button
                    type="button"
                    onClick={() => csvInputRef.current?.click()}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[11px] font-medium"
                  >
                    <FileSpreadsheet className="w-3.5 h-3.5 text-accent" />
                    {t('importer.importCsvFile')}
                  </button>
                  {passwordsCsvName && (
                    <span className="text-[11px] font-mono text-chrome truncate max-w-[220px]">
                      {passwordsCsvName}
                    </span>
                  )}
                  {detectedBrowsers.length === 0 && passwordsCsvText.trim() && (
                    <button
                      type="button"
                      disabled={importingBrowserId !== null || vaultLockedForCsv}
                      onClick={() => void handleRunImport('csv')}
                      className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[11px] font-semibold hover:opacity-90 disabled:opacity-50"
                    >
                      <Download
                        className={`w-3.5 h-3.5 ${importingBrowserId === 'csv' ? 'animate-spin' : ''}`}
                      />
                      {importingBrowserId === 'csv'
                        ? t('importer.importing')
                        : t('importer.importBtn')}
                    </button>
                  )}
                </div>
              </div>
            )}
          </div>

          <button
            type="button"
            disabled={detectingBrowsers}
            onClick={detectBrowsers}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome hover:bg-chrome-hover text-[12px] font-medium disabled:opacity-50 shrink-0"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${detectingBrowsers ? 'animate-spin' : ''}`} />
            {t('importer.detectBtn')}
          </button>
        </div>

        {lastImportResult && (
          <div className="p-3 rounded-xl bg-[var(--aether-success-bg)] border border-emerald-500/35 text-[var(--aether-success-fg)] text-[12px] space-y-1">
            <div>
              {t('importer.summaryResult', {
                bookmarks: lastImportResult.bookmarksImported,
                history: lastImportResult.historyImported ?? 0,
                passwords: lastImportResult.passwordsImported ?? 0,
              })}
            </div>
            {lastImportResult.errors && lastImportResult.errors.length > 0 && (
              <div className="text-[11px] text-[var(--aether-warning-fg)]">
                {lastImportResult.errors.join(' · ')}
              </div>
            )}
          </div>
        )}

        {detectedBrowsers.length === 0 ? (
          <div className="py-8 text-center text-[12px] text-chrome-muted">
            {t('importer.noneFound')}
          </div>
        ) : (
          <div className="space-y-2">
            {detectedBrowsers.map((b) => {
              const busy = importingBrowserId === b.id;
              return (
                <div
                  key={`${b.id}-${b.profilePath}`}
                  className="flex flex-wrap items-center justify-between gap-3 p-3 rounded-xl bg-chrome-bg border border-chrome"
                >
                  <div className="min-w-0 flex-1">
                    <div className="text-[13px] font-semibold flex items-center gap-2">
                      <Globe className="w-4 h-4 text-accent shrink-0" />
                      <span className="truncate">{b.name}</span>
                    </div>
                    <div className="text-[11px] text-chrome-muted truncate">
                      {t('importer.bookmarksCount', { count: b.bookmarkCountEstimate })}
                      {b.hasHistory ? ` · ${b.historyCountEstimate} ${t('importer.history')}` : ''} ·{' '}
                      {b.profilePath}
                    </div>
                  </div>
                  <button
                    type="button"
                    disabled={busy || importingBrowserId !== null || !canImportAny}
                    onClick={() => void handleRunImport(b.id)}
                    className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90 disabled:opacity-50 shrink-0"
                  >
                    <Download className={`w-3.5 h-3.5 ${busy ? 'animate-spin' : ''}`} />
                    {busy ? t('importer.importing') : t('importer.importBtn')}
                  </button>
                </div>
              );
            })}
          </div>
        )}
      </SettingCard>
    </>
  );
};
