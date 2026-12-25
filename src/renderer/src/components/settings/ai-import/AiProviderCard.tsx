import React, { useCallback, useEffect, useRef, useState } from 'react';
import { CheckCircle2, Eye, EyeOff, Loader2, RefreshCw, Save, Trash2 } from 'lucide-react';
import { useLatestRef } from '../../../hooks/useLatestRef';
import { useApi, useSettingsCore, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { AI_PROVIDER_DEFAULTS, isLocalAiEndpoint, isValidAiEndpoint } from '../../../utils/aiDefaults';
import { SettingCard } from '../SettingsPrimitives';

export const AiProviderCard: React.FC<{
  compact: boolean;
  onSettingSaved?: () => void;
}> = ({ compact, onSettingSaved }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { t } = useI18n();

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
  const aiKeyDirtyRef = useLatestRef(aiKeyDirty);
  const aiEndpointRef = useLatestRef(aiEndpoint);
  const [showApiKey, setShowApiKey] = useState(false);
  const [aiEndpointError, setAiEndpointError] = useState('');
  const [savingConfig, setSavingConfig] = useState(false);
  const [clearingKey, setClearingKey] = useState(false);
  const [testingConnection, setTestingConnection] = useState(false);
  const [connectionResult, setConnectionResult] = useState<{ ok: boolean; msg: string } | null>(
    null
  );
  const [ollamaModels, setOllamaModels] = useState<string[]>([]);
  const [loadingModels, setLoadingModels] = useState(false);
  const [modelsError, setModelsError] = useState<string | null>(null);
  const modelsReqSeqRef = useRef(0);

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
      void fetchOllamaModels(settings.aiEndpoint || aiEndpointRef.current);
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
    setConnectionResult(null);
    const preset = AI_PROVIDER_DEFAULTS[nextProvider];
    if (preset) {
      const isKnownDefaultEndpoint =
        !aiEndpoint.trim() ||
        Object.values(AI_PROVIDER_DEFAULTS).some((d) => d.endpoint && d.endpoint === aiEndpoint);
      if (nextProvider === 'ollama') {
        if (isKnownDefaultEndpoint || !isLocalAiEndpoint(aiEndpoint)) {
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
    if (savingConfig) return;
    if (!isValidAiEndpoint(aiEndpoint, aiProvider)) {
      const msg = t('ai.invalidEndpoint');
      setAiEndpointError(msg);
      showToast(msg, 'error');
      return;
    }
    setAiEndpointError('');
    setSavingConfig(true);
    try {
      await api.settings.update(buildAiUpdatePatch());
      setAiApiKey('');
      setShowApiKey(false);
      setAiKeyDirty(false);
      onSettingSaved?.();
      showToast(`${t('ai.title')} — ${t('common.save')}`, 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setSavingConfig(false);
    }
  };

  const handleClearApiKey = async () => {
    if (clearingKey) return;
    setClearingKey(true);
    try {
      await api.settings.update({ aiApiKey: '' });
      setAiApiKey('');
      setAiKeyDirty(false);
      setShowApiKey(false);
      onSettingSaved?.();
      showToast(t('ai.keyCleared'), 'info');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setClearingKey(false);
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

  return (
    <SettingCard title={t('ai.provider')}>
      <form onSubmit={handleSaveAiConfig} className="space-y-3">
        <div className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-3'}`}>
          {[
            { id: 'ollama', label: t('ai.providerOllama') },
            { id: 'lmstudio', label: 'LM Studio (Local)' },
            { id: 'llamacpp', label: 'llama.cpp (Local)' },
            { id: 'openai', label: t('ai.providerOpenAi') },
            { id: 'anthropic', label: t('ai.providerAnthropic') },
            { id: 'custom', label: t('doh.custom') },
          ].map((prov) => (
            <button
              key={prov.id}
              type="button"
              aria-pressed={aiProvider === prov.id}
              onClick={() => handleProviderChange(prov.id)}
              className={`px-3.5 py-2.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-caption font-medium text-start transition-colors ${
                aiProvider === prov.id
                  ? 'ring-2 ring-[var(--aether-tonal-indigo)] text-chrome font-semibold'
                  : 'hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary'
              }`}
            >
              {prov.label}
            </button>
          ))}
        </div>

        <div className="space-y-2.5 pt-1">
          <label className="block space-y-1">
            <span className="text-micro text-chrome-muted">{t('ai.endpoint')}</span>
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
              className={`w-full px-3 py-1.5 rounded-ae-lg bg-tonal-tile border text-caption font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 focus:border-accent shadow-ae-rest ${
                aiEndpointError ? 'border-[var(--aether-danger-border)]' : 'border-transparent'
              }`}
            />
            {aiEndpointError && (
              <span className="block text-micro text-[var(--aether-danger-fg)]">
                {aiEndpointError}
              </span>
            )}
          </label>
          <div className="space-y-1">
            <label htmlFor="aether-ai-model-input" className="block space-y-1">
              <span className="text-micro text-chrome-muted">{t('ai.model')}</span>
              <div className="flex gap-1.5">
                <input
                  id="aether-ai-model-input"
                  value={aiModel}
                  onChange={(e) => setAiModel(e.target.value)}
                  placeholder="llama3.2"
                  className="flex-1 min-w-0 px-3 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
                />
                {aiProvider === 'ollama' && (
                  <button
                    type="button"
                    disabled={loadingModels}
                    aria-label={t('ai.refreshModels')}
                    title={t('ai.refreshModels')}
                    onClick={() => void fetchOllamaModels()}
                    className="p-2 rounded-ae-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-chrome-muted hover:text-chrome shrink-0 disabled:opacity-50"
                  >
                    <RefreshCw className={`w-3.5 h-3.5 ${loadingModels ? 'animate-spin motion-reduce:animate-none' : ''}`} />
                  </button>
                )}
              </div>
            </label>
            {aiProvider === 'ollama' && (
              <div className="pt-1 space-y-1">
                {ollamaModels.length > 0 ? (
                  <>
                    <span className="block text-micro text-chrome-muted">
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
                            className={`px-2.5 py-0.5 rounded-ae-md text-micro font-mono transition-colors ${
                              isSelected
                                ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-semibold'
                                : 'bg-tonal-tile shadow-ae-rest text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
                            }`}
                          >
                            {modelName}
                          </button>
                        );
                      })}
                    </div>
                  </>
                ) : !loadingModels && modelsError ? (
                  <span className="block text-micro text-[var(--aether-danger-fg)]">
                    {modelsError}
                  </span>
                ) : !loadingModels ? (
                  <span className="block text-micro text-chrome-muted">
                    {t('ai.noLocalModels')}
                  </span>
                ) : null}
              </div>
            )}
          </div>
          <label className="block space-y-1">
            <span className="text-micro text-chrome-muted">{t('ai.apiKey')}</span>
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
                className="flex-1 min-w-0 px-3 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
              />
              <button
                type="button"
                disabled={aiApiKey.length === 0}
                aria-label={showApiKey ? t('ai.hideKey') : t('ai.showKey')}
                aria-pressed={showApiKey && aiApiKey.length > 0}
                title={showApiKey ? t('ai.hideKey') : t('ai.showKey')}
                onClick={() => setShowApiKey((v) => !v)}
                className="p-2 rounded-ae-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-chrome-muted hover:text-chrome disabled:opacity-40 disabled:cursor-not-allowed shrink-0"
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
                  disabled={clearingKey}
                  onClick={() => void handleClearApiKey()}
                  aria-label={t('ai.clearKey')}
                  title={t('ai.clearKey')}
                  className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-ae-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] hover:opacity-90 text-micro font-medium shrink-0"
                >
                  <Trash2 className="w-3 h-3" />
                  <span>{t('ai.clearKey')}</span>
                </button>
              )}
            </div>
            <span className="block text-micro text-chrome-muted pt-0.5">
              {t('ai.apiKeySecurityNote')}
            </span>
          </label>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
          <div className="min-w-0">
            {connectionResult && (
              <span
                className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full text-micro font-medium ${
                  connectionResult.ok
                    ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                    : 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
                }`}
              >
                <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                <span className="truncate max-w-[240px]">{connectionResult.msg}</span>
              </span>
            )}
          </div>
          <div className="flex flex-wrap items-center gap-2 ms-auto">
            <button
              type="button"
              disabled={testingConnection}
              onClick={() => void handleTestConnection()}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-caption font-medium disabled:opacity-50"
            >
              {testingConnection ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none text-[var(--aether-tonal-indigo)]" />
              ) : (
                <CheckCircle2 className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
              )}
              {t('ai.testConnection')}
            </button>
            <button
              type="submit"
              disabled={savingConfig}
              className="aether-btn-primary px-3.5 py-1.5"
            >
              <Save className="w-3.5 h-3.5" />
              {t('common.save')}
            </button>
          </div>
        </div>
      </form>
    </SettingCard>
  );
};
