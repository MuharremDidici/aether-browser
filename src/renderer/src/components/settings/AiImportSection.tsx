import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  CheckCircle2,
  Eye,
  EyeOff,
  FileSpreadsheet,
  Globe,
  Loader2,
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
import {
  useApi,
  useBookmarks,
  useSettingsCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { Checkbox } from '../Checkbox';
import { ToggleSwitch } from '../ToggleSwitch';
import { SectionTitle, SettingCard } from './SettingsPrimitives';

const AI_PROVIDER_DEFAULTS: Record<string, { endpoint: string; model: string }> = {
  ollama: { endpoint: 'http://127.0.0.1:11434', model: 'llama3.2' },
  openai: { endpoint: 'https://api.openai.com/v1', model: 'gpt-4o-mini' },
  anthropic: { endpoint: 'https://api.anthropic.com/v1', model: 'claude-3-5-sonnet-latest' },
  custom: { endpoint: '', model: '' },
};

function isValidAiEndpoint(raw: string, provider: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) {
    return provider !== 'custom';
  }
  if (/[\u0000-\u001f\u007f\s]/.test(trimmed)) return false;
  try {
    const parsed = new URL(trimmed);
    return (parsed.protocol === 'http:' || parsed.protocol === 'https:') && Boolean(parsed.hostname);
  } catch {
    return false;
  }
}

export const AiAssistantSection: React.FC<{
  compact?: boolean;
  onSettingSaved?: () => void;
}> = ({ compact = false, onSettingSaved }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { t } = useI18n();

  const sidebarApps: SidebarApp[] = settings.sidebarApps ?? DEFAULT_SIDEBAR_APPS;
  const defaultSidebarIds = new Set(DEFAULT_SIDEBAR_APPS.map((a) => a.id));

  const initialProvider = settings.aiProvider || 'ollama';
  const initialDefaults = AI_PROVIDER_DEFAULTS[initialProvider];
  const [aiProvider, setAiProvider] = useState(initialProvider);
  const [aiEndpoint, setAiEndpoint] = useState(
    settings.aiEndpoint || initialDefaults?.endpoint || 'http://127.0.0.1:11434'
  );
  const [aiModel, setAiModel] = useState(
    settings.aiModel || initialDefaults?.model || 'llama3.2'
  );
  const [aiApiKey, setAiApiKey] = useState(settings.aiApiKey || '');
  const [aiKeyDirty, setAiKeyDirty] = useState(false);
  const aiKeyDirtyRef = useRef(false);
  aiKeyDirtyRef.current = aiKeyDirty;
  const [showApiKey, setShowApiKey] = useState(false);
  const [aiEndpointError, setAiEndpointError] = useState('');
  const [testingConnection, setTestingConnection] = useState(false);
  const [connectionResult, setConnectionResult] = useState<{ ok: boolean; msg: string } | null>(
    null
  );
  const [ollamaModels, setOllamaModels] = useState<string[]>([]);
  const [loadingModels, setLoadingModels] = useState(false);
  const [modelsError, setModelsError] = useState<string | null>(null);
  const modelsReqSeqRef = useRef(0);

  const [appName, setAppName] = useState('');
  const [appUrl, setAppUrl] = useState('');
  const [appError, setAppError] = useState('');

  useEffect(() => {
    const prov = settings.aiProvider || 'ollama';
    const def = AI_PROVIDER_DEFAULTS[prov];
    setAiProvider(prov);
    setAiEndpoint(settings.aiEndpoint || def?.endpoint || '');
    setAiEndpointError('');
  }, [settings.aiProvider, settings.aiEndpoint]);

  useEffect(() => {
    const prov = settings.aiProvider || 'ollama';
    const def = AI_PROVIDER_DEFAULTS[prov];
    setAiModel(settings.aiModel || def?.model || '');
  }, [settings.aiProvider, settings.aiModel]);

  useEffect(() => {
    if (aiKeyDirtyRef.current) return;
    setAiApiKey(settings.aiApiKey || '');
    setAiKeyDirty(false);
  }, [settings.aiApiKey, settings.aiApiKeyConfigured]);

  const fetchOllamaModels = useCallback(
    async (endpointOverride?: string) => {
      const seq = ++modelsReqSeqRef.current;
      const ep = (endpointOverride ?? aiEndpoint).trim();
      setLoadingModels(true);
      setModelsError(null);
      try {
        const res = await api.ai.listModels(ep || undefined);
        if (modelsReqSeqRef.current !== seq) return;
        if (res.ok) {
          setOllamaModels(res.models ?? []);
        } else {
          setOllamaModels([]);
          setModelsError(res.error || t('ai.connectionFailed'));
        }
      } catch (err) {
        if (modelsReqSeqRef.current !== seq) return;
        setOllamaModels([]);
        setModelsError(err instanceof Error ? err.message : t('ai.connectionFailed'));
      } finally {
        if (modelsReqSeqRef.current === seq) {
          setLoadingModels(false);
        }
      }
    },
    [api, aiEndpoint, t]
  );

  useEffect(() => {
    if (aiProvider === 'ollama') {
      void fetchOllamaModels(aiEndpoint);
    } else {
      modelsReqSeqRef.current++;
      setOllamaModels([]);
      setModelsError(null);
      setLoadingModels(false);
    }
    // Only auto-refresh when switching to Ollama or syncing saved endpoint; manual edits use blur/refresh.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [aiProvider, settings.aiEndpoint]);

  const handleProviderChange = (nextProvider: string) => {
    setAiProvider(nextProvider);
    setAiEndpointError('');
    const preset = AI_PROVIDER_DEFAULTS[nextProvider];
    if (preset) {
      const isKnownDefaultEndpoint =
        !aiEndpoint.trim() ||
        Object.values(AI_PROVIDER_DEFAULTS).some((d) => d.endpoint && d.endpoint === aiEndpoint);
      if (nextProvider === 'ollama') {
        const isLocalOllama = /^https?:\/\/(127\.0\.0\.1|localhost|\[::1\])(:\d+)?(\/|$)/i.test(
          aiEndpoint.trim()
        );
        if (isKnownDefaultEndpoint || !isLocalOllama) {
          setAiEndpoint(preset.endpoint);
        }
      } else if (isKnownDefaultEndpoint) {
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

  const buildAiUpdatePatch = () => {
    const patch: Partial<typeof settings> = {
      aiProvider,
      aiEndpoint: aiEndpoint.trim(),
      aiModel: aiModel.trim(),
    };
    if (aiKeyDirty) {
      patch.aiApiKey = aiApiKey.trim();
    }
    return patch;
  };

  const handleSaveAiConfig = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!isValidAiEndpoint(aiEndpoint, aiProvider)) {
      const msg = t('ai.invalidEndpoint');
      setAiEndpointError(msg);
      showToast(msg, 'error');
      return;
    }
    setAiEndpointError('');
    try {
      await api.settings.update(buildAiUpdatePatch());
      setAiApiKey('');
      setShowApiKey(false);
      setAiKeyDirty(false);
      onSettingSaved?.();
      showToast(`${t('ai.title')} — ${t('common.save')}`, 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleClearApiKey = async () => {
    try {
      await api.settings.update({ aiApiKey: '' });
      setAiApiKey('');
      setAiKeyDirty(false);
      setShowApiKey(false);
      onSettingSaved?.();
      showToast(t('ai.keyCleared'), 'info');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleTestConnection = async () => {
    if (testingConnection) return;
    if (!isValidAiEndpoint(aiEndpoint, aiProvider)) {
      const msg = t('ai.invalidEndpoint');
      setAiEndpointError(msg);
      showToast(msg, 'error');
      return;
    }
    setAiEndpointError('');
    setTestingConnection(true);
    setConnectionResult(null);
    try {
      const draftConfig = {
        provider: aiProvider,
        endpoint: aiEndpoint.trim() || undefined,
        model: aiModel.trim() || undefined,
        ...(aiKeyDirty ? { apiKey: aiApiKey.trim() } : {}),
      };
      const res = await api.ai.chat(
        [{ role: 'user', content: 'Reply with OK.' }],
        { includePageContext: false },
        draftConfig
      );
      if (res.ok) {
        setConnectionResult({ ok: true, msg: t('ai.connectionOk') });
        showToast(t('ai.connectionOk'), 'success');
      } else {
        const errText = res.error || t('ai.connectionFailed');
        setConnectionResult({ ok: false, msg: errText });
        showToast(errText, 'error');
      }
    } catch (err) {
      const errText = err instanceof Error ? err.message : t('ai.connectionFailed');
      setConnectionResult({ ok: false, msg: errText });
      showToast(errText, 'error');
    } finally {
      setTestingConnection(false);
    }
  };

  const handleToggleSidebarApp = async (id: string, enabled: boolean) => {
    try {
      const next = sidebarApps.map((a) => (a.id === id ? { ...a, enabled } : a));
      await api.settings.update({ sidebarApps: next });
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleAddSidebarApp = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = appName.trim();
    let url = appUrl.trim();
    if (!name || !url) {
      setAppError(!name ? t('newtab.siteNamePlaceholder') : t('newtab.invalidUrl'));
      return;
    }
    setAppError('');
    if (!/^https?:\/\//i.test(url)) url = `https://${url}`;
    try {
      const parsed = new URL(url);
      if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
        setAppError(t('newtab.invalidUrl'));
        showToast(t('common.actionFailed'), 'error');
        return;
      }
      url = parsed.toString();
    } catch {
      setAppError(t('newtab.invalidUrl'));
      showToast(t('common.actionFailed'), 'error');
      return;
    }
    const next: SidebarApp[] = [
      ...sidebarApps,
      { id: `app-${Date.now()}`, name, url, icon: 'globe', enabled: true },
    ];
    try {
      await api.settings.update({ sidebarApps: next });
      onSettingSaved?.();
      setAppName('');
      setAppUrl('');
      setAppError('');
      showToast(`${t('sidebarApps.title')}: ${name}`, 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleDeleteSidebarApp = async (id: string) => {
    try {
      const next = sidebarApps.filter((a) => a.id !== id);
      await api.settings.update({ sidebarApps: next });
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  return (
    <>
      <SectionTitle title={t('ai.title')} desc={t('settings.aiSubtitle')} />

      <SettingCard title={t('ai.provider')}>
        <form onSubmit={handleSaveAiConfig} className="space-y-3">
          <div className={`grid gap-2 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}>
            {[
              { id: 'ollama', label: t('ai.providerOllama') },
              { id: 'openai', label: t('ai.providerOpenAi') },
              { id: 'anthropic', label: t('ai.providerAnthropic') },
              { id: 'custom', label: t('doh.custom') },
            ].map((prov) => (
              <button
                key={prov.id}
                type="button"
                aria-pressed={aiProvider === prov.id}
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
                aria-label={t('ai.endpoint')}
                value={aiEndpoint}
                onChange={(e) => {
                  setAiEndpoint(e.target.value);
                  if (aiEndpointError) setAiEndpointError('');
                }}
                onBlur={() => {
                  if (aiProvider === 'ollama' && isValidAiEndpoint(aiEndpoint, aiProvider)) {
                    void fetchOllamaModels(aiEndpoint);
                  }
                }}
                placeholder="http://127.0.0.1:11434"
                className={`w-full px-3 py-1.5 rounded-lg bg-chrome-bg border text-[12px] font-mono outline-none focus:border-accent ${
                  aiEndpointError ? 'border-[var(--aether-danger-border)]' : 'border-chrome'
                }`}
              />
              {aiEndpointError && (
                <span className="block text-[11px] text-[var(--aether-danger-fg)]">
                  {aiEndpointError}
                </span>
              )}
            </label>
            <div className="space-y-1">
              <label htmlFor="aether-ai-model-input" className="block space-y-1">
                <span className="text-[11px] text-chrome-muted">{t('ai.model')}</span>
                <div className="flex gap-1.5">
                  <input
                    id="aether-ai-model-input"
                    value={aiModel}
                    onChange={(e) => setAiModel(e.target.value)}
                    placeholder="llama3.2"
                    className="flex-1 min-w-0 px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
                  />
                  {aiProvider === 'ollama' && (
                    <button
                      type="button"
                      disabled={loadingModels}
                      aria-label={t('ai.refreshModels')}
                      title={t('ai.refreshModels')}
                      onClick={() => void fetchOllamaModels()}
                      className="p-2 rounded-lg bg-chrome-bg border border-chrome text-chrome-muted hover:text-chrome shrink-0 disabled:opacity-50"
                    >
                      <RefreshCw className={`w-3.5 h-3.5 ${loadingModels ? 'animate-spin' : ''}`} />
                    </button>
                  )}
                </div>
              </label>
              {aiProvider === 'ollama' && (
                <div className="pt-1 space-y-1">
                  {ollamaModels.length > 0 ? (
                    <>
                      <span className="block text-[10px] text-chrome-muted">
                        {t('ai.localModels')}
                      </span>
                      <div className="flex flex-wrap gap-1.5">
                        {ollamaModels.map((modelName) => {
                          const isSelected = modelName === aiModel.trim();
                          return (
                            <button
                              key={modelName}
                              type="button"
                              onClick={() => setAiModel(modelName)}
                              className={`px-2 py-0.5 rounded-md border text-[11px] font-mono transition-colors ${
                                isSelected
                                  ? 'border-accent bg-accent-soft text-accent'
                                  : 'border-chrome bg-chrome-bg text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
                              }`}
                            >
                              {modelName}
                            </button>
                          );
                        })}
                      </div>
                    </>
                  ) : !loadingModels && modelsError ? (
                    <span className="block text-[11px] text-[var(--aether-danger-fg)]">
                      {modelsError}
                    </span>
                  ) : !loadingModels ? (
                    <span className="block text-[11px] text-chrome-muted">
                      {t('ai.noLocalModels')}
                    </span>
                  ) : null}
                </div>
              )}
            </div>
            <label className="block space-y-1">
              <span className="text-[11px] text-chrome-muted">{t('ai.apiKey')}</span>
              <div className="flex gap-1.5">
                <input
                  type={showApiKey ? 'text' : 'password'}
                  aria-label={t('ai.apiKey')}
                  value={aiApiKey}
                  onChange={(e) => {
                    const nextVal = e.target.value;
                    setAiApiKey(nextVal);
                    setAiKeyDirty(true);
                    if (!nextVal) {
                      setShowApiKey(false);
                    }
                  }}
                  placeholder={
                    aiProvider === 'ollama'
                      ? '—'
                      : settings.aiApiKeyConfigured && !aiKeyDirty
                        ? '••••••••••••'
                        : 'sk-...'
                  }
                  className="flex-1 min-w-0 px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
                />
                <button
                  type="button"
                  disabled={aiApiKey.length === 0}
                  aria-label={showApiKey ? t('ai.hideKey') : t('ai.showKey')}
                  aria-pressed={showApiKey && aiApiKey.length > 0}
                  title={showApiKey ? t('ai.hideKey') : t('ai.showKey')}
                  onClick={() => setShowApiKey((v) => !v)}
                  className="p-2 rounded-lg bg-chrome-bg border border-chrome text-chrome-muted hover:text-chrome disabled:opacity-40 disabled:cursor-not-allowed shrink-0"
                >
                  {showApiKey ? (
                    <EyeOff className="w-3.5 h-3.5" />
                  ) : (
                    <Eye className="w-3.5 h-3.5" />
                  )}
                </button>
                {(settings.aiApiKeyConfigured || aiApiKey.length > 0) && (
                  <button
                    type="button"
                    onClick={() => void handleClearApiKey()}
                    aria-label={t('ai.clearKey')}
                    title={t('ai.clearKey')}
                    className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[11px] font-medium shrink-0"
                  >
                    <Trash2 className="w-3 h-3" />
                    <span>{t('ai.clearKey')}</span>
                  </button>
                )}
              </div>
              <span className="block text-[11px] text-chrome-muted pt-0.5">
                {t('ai.apiKeySecurityNote')}
              </span>
            </label>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
            <div className="min-w-0">
              {connectionResult && (
                <span
                  className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full text-[11px] font-medium ${
                    connectionResult.ok
                      ? 'bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)]'
                      : 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
                  }`}
                >
                  <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                  <span className="truncate max-w-[240px]">{connectionResult.msg}</span>
                </span>
              )}
            </div>
            <div className="flex flex-wrap items-center gap-2 ml-auto">
              <button
                type="button"
                disabled={testingConnection}
                onClick={() => void handleTestConnection()}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome hover:bg-chrome-hover text-[12px] font-medium disabled:opacity-50"
              >
                {testingConnection ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin text-accent" />
                ) : (
                  <CheckCircle2 className="w-3.5 h-3.5 text-accent" />
                )}
                {t('ai.testConnection')}
              </button>
              <button
                type="submit"
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90"
              >
                <Save className="w-3.5 h-3.5" />
                {t('common.save')}
              </button>
            </div>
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
                    onClick={() => void handleDeleteSidebarApp(app.id)}
                    className="p-1 rounded hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                )}
                <ToggleSwitch
                  ariaLabel={app.name}
                  checked={app.enabled}
                  onChange={(v) => void handleToggleSidebarApp(app.id, v)}
                />
              </div>
            </div>
          ))}
        </div>

        <form onSubmit={handleAddSidebarApp} className="pt-2 border-t border-chrome space-y-2">
          <div className={`grid gap-2 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}>
            <input
              required
              value={appName}
              onChange={(e) => {
                setAppName(e.target.value);
                if (appError) setAppError('');
              }}
              placeholder={t('newtab.siteNamePlaceholder')}
              aria-label={t('newtab.siteNamePlaceholder')}
              className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
            />
            <input
              required
              value={appUrl}
              onChange={(e) => {
                setAppUrl(e.target.value);
                if (appError) setAppError('');
              }}
              placeholder="https://..."
              aria-label="URL"
              className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
            />
          </div>
          {appError && (
            <p className="text-[11px] text-[var(--aether-danger-fg)]">{appError}</p>
          )}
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
  const api = useApi();
  const { openInternalPage } = useTabsCore();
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

  const vaultLockedForCsv =
    importPasswordsCsv && (vaultStatus === null || !vaultStatus.initialized || !vaultStatus.unlocked);
  const showVaultLockedHint =
    importPasswordsCsv && vaultStatus !== null && (!vaultStatus.initialized || !vaultStatus.unlocked);

  useEffect(() => {
    if (vaultLockedForCsv) {
      setPasswordsCsvText('');
      setPasswordsCsvName('');
    }
  }, [vaultLockedForCsv]);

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
              <div className="p-3 rounded-xl bg-chrome-bg border border-chrome space-y-2">
                <p className="text-[11px] text-chrome-muted">{t('importer.passwordsCsvHint')}</p>

                {showVaultLockedHint && (
                  <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-xl bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[var(--aether-warning-fg)] text-[11px] font-medium">
                    <div className="flex items-center gap-2 min-w-0">
                      <Lock className="w-3.5 h-3.5 shrink-0" />
                      <span>{t('importer.vaultLockedHint')}</span>
                    </div>
                    <button
                      type="button"
                      onClick={() => void openInternalPage('vault')}
                      className="px-2.5 py-1 rounded-lg bg-chrome-surface border border-chrome text-chrome text-[11px] font-semibold hover:bg-chrome-hover shrink-0"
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
                    onChange={(e) => void handleCsvFileChange(e)}
                    className="hidden"
                  />
                  <button
                    type="button"
                    disabled={vaultLockedForCsv || importingBrowserId !== null}
                    onClick={() => csvInputRef.current?.click()}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[11px] font-medium disabled:opacity-50"
                  >
                    <FileSpreadsheet className="w-3.5 h-3.5 text-accent" />
                    {t('importer.importCsvFile')}
                  </button>
                  {passwordsCsvName && (
                    <span className="text-[11px] font-mono text-chrome truncate max-w-[220px]">
                      {passwordsCsvName}
                    </span>
                  )}
                  {(passwordsCsvText || passwordsCsvName) && (
                    <button
                      type="button"
                      disabled={importingBrowserId !== null}
                      onClick={() => {
                        setPasswordsCsvText('');
                        setPasswordsCsvName('');
                        if (csvInputRef.current) {
                          csvInputRef.current.value = '';
                        }
                      }}
                      aria-label={t('common.clear')}
                      className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-chrome-surface border border-chrome hover:bg-chrome-hover text-[11px] font-medium text-chrome-muted hover:text-chrome disabled:opacity-50"
                    >
                      <Trash2 className="w-3 h-3" />
                      <span>{t('common.clear')}</span>
                    </button>
                  )}
                  {passwordsCsvText.trim() && (
                    <button
                      type="button"
                      disabled={importingBrowserId !== null || vaultLockedForCsv}
                      onClick={() => void handleRunImport('csv', true)}
                      className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[11px] font-semibold hover:opacity-90 disabled:opacity-50"
                    >
                      {importingBrowserId === 'csv' ? (
                        <Loader2 className="w-3.5 h-3.5 animate-spin" />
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
            )}
          </div>

          <button
            type="button"
            disabled={detectingBrowsers}
            onClick={() => void detectBrowsers()}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome hover:bg-chrome-hover text-[12px] font-medium disabled:opacity-50 shrink-0"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${detectingBrowsers ? 'animate-spin' : ''}`} />
            {t('importer.detectBtn')}
          </button>
        </div>

        {lastImportResult && (
          <div
            className={`p-3 rounded-xl border text-[12px] space-y-1 ${
              lastImportResult.errors && lastImportResult.errors.length > 0
                ? 'bg-[var(--aether-warning-bg)] border-[var(--aether-warning-border)] text-[var(--aether-warning-fg)]'
                : 'bg-[var(--aether-success-bg)] border-[var(--aether-success-border)] text-[var(--aether-success-fg)]'
            }`}
          >
            <div>
              {t('importer.summaryResult', {
                bookmarks: lastImportResult.bookmarksImported,
                history: lastImportResult.historyImported ?? 0,
                passwords: lastImportResult.passwordsImported ?? 0,
              })}
            </div>
            {(lastImportResult as ImportResult & { passwordsRequireCsv?: boolean })
              .passwordsRequireCsv && (
              <div className="text-[11px] text-chrome-secondary">
                {t('importer.passwordsNeedCsv')}
              </div>
            )}
            {lastImportResult.errors && lastImportResult.errors.length > 0 && (
              <div className="text-[11px] font-medium">
                {t('importer.partialError', { error: lastImportResult.errors.join(' · ') })}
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
                    disabled={busy || importingBrowserId !== null || !canImportBrowser}
                    onClick={() => void handleRunImport(b.id, false)}
                    className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90 disabled:opacity-50 shrink-0"
                  >
                    {busy ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <FileSpreadsheet className="w-3.5 h-3.5" />
                    )}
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
