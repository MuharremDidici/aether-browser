import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  Bot,
  Check,
  CheckCircle2,
  Eye,
  EyeOff,
  FileSpreadsheet,
  Globe,
  KeyRound,
  Loader2,
  Lock,
  PanelLeft,
  Plus,
  RefreshCw,
  Save,
  ShieldOff,
  Sparkles,
  Trash2,
} from 'lucide-react';
import { DEFAULT_SIDEBAR_APPS } from '@shared/constants';
import type {
  AiPosture,
  DetectedBrowser,
  ImportOptions,
  ImportResult,
  SidebarApp,
} from '@shared/types';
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
  lmstudio: { endpoint: 'http://127.0.0.1:1234/v1', model: 'local-model' },
  llamacpp: { endpoint: 'http://127.0.0.1:8080/v1', model: 'local-model' },
  openai: { endpoint: 'https://api.openai.com/v1', model: 'gpt-4o-mini' },
  anthropic: { endpoint: 'https://api.anthropic.com/v1', model: 'claude-3-5-sonnet-latest' },
  custom: { endpoint: '', model: '' },
};

const UNIVERSAL_IMPORT_SOURCES: ReadonlyArray<{
  id: string;
  name: string;
  kind: 'browser' | 'vault';
  summary: string;
}> = [
  { id: 'zen', name: 'Zen', kind: 'browser', summary: 'Bookmarks, History & Spaces' },
  { id: 'arc', name: 'Arc', kind: 'browser', summary: 'Bookmarks, History & Pinned Spaces' },
  { id: 'ardia', name: 'Ardia', kind: 'browser', summary: 'Bookmarks & Browsing History' },
  { id: 'compass', name: 'Compass', kind: 'browser', summary: 'Bookmarks & Browsing History' },
  { id: 'bitwarden', name: 'Bitwarden', kind: 'vault', summary: 'Encrypted Vault CSV' },
  { id: '1password', name: '1Password', kind: 'vault', summary: 'Passwords CSV Export' },
  { id: 'keepass', name: 'KeePass', kind: 'vault', summary: 'Passwords CSV Export' },
];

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

  const handleSelectPosture = async (posture: AiPosture) => {
    try {
      await api.pilot?.setPosture(posture);
      await api.settings.update({
        aiPosture: posture,
        featureCapabilitiesOverride: {
          ...(settings.featureCapabilitiesOverride ?? {}),
          aiPosture: posture,
        },
      });
      onSettingSaved?.();
      showToast(t('settings.savedToast'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const activePosture: AiPosture = settings.aiPosture ?? 'pure';

  return (
    <>
      <SectionTitle title={t('ai.title')} desc={t('settings.aiSubtitle')} />

      {/* AI Posture Selector (Pure / Assist / Pilot) */}
      <SettingCard title={t('pilot.postureLabel')}>
        <div
          role="group"
          aria-label={t('pilot.postureLabel')}
          className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-3'}`}
        >
          {(
            [
              {
                id: 'pure' as AiPosture,
                title: t('pilot.posturePure'),
                desc: t('pilot.posturePureDesc'),
                icon: <ShieldOff className="w-4 h-4 text-chrome-muted shrink-0" />,
              },
              {
                id: 'assist' as AiPosture,
                title: t('pilot.postureAssist'),
                desc: t('pilot.postureAssistDesc'),
                icon: <Bot className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />,
              },
              {
                id: 'pilot' as AiPosture,
                title: t('pilot.posturePilot'),
                desc: t('pilot.posturePilotDesc'),
                icon: <Sparkles className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />,
              },
            ] as const
          ).map((opt) => {
            const active = activePosture === opt.id;
            return (
              <button
                key={opt.id}
                type="button"
                data-ai-posture={opt.id}
                aria-pressed={active}
                onClick={() => void handleSelectPosture(opt.id)}
                className={`flex flex-col gap-1.5 p-3 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-left transition-colors ${
                  active
                    ? 'ring-2 ring-[var(--aether-tonal-indigo)]'
                    : 'hover:bg-[var(--aether-tonal-surface)]'
                }`}
              >
                <div className="flex items-center justify-between gap-1.5">
                  <span className="inline-flex items-center gap-1.5 min-w-0">
                    {opt.icon}
                    <span
                      className={`text-[12px] font-semibold truncate ${
                        active ? 'text-[var(--aether-tonal-indigo)]' : 'text-chrome'
                      }`}
                    >
                      {opt.title}
                    </span>
                  </span>
                  {active && <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />}
                </div>
                <p className="text-[11px] text-chrome-muted leading-snug">{opt.desc}</p>
              </button>
            );
          })}
        </div>
      </SettingCard>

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
                className={`px-3.5 py-2.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium text-left transition-colors ${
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
                className={`w-full px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border text-[12px] font-mono outline-none focus:border-accent shadow-[var(--aether-shadow-rest)] ${
                  aiEndpointError ? 'border-[var(--aether-danger-border)]' : 'border-transparent'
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
                    className="flex-1 min-w-0 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono outline-none"
                  />
                  {aiProvider === 'ollama' && (
                    <button
                      type="button"
                      disabled={loadingModels}
                      aria-label={t('ai.refreshModels')}
                      title={t('ai.refreshModels')}
                      onClick={() => void fetchOllamaModels()}
                      className="p-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-chrome-muted hover:text-chrome shrink-0 disabled:opacity-50"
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
                              className={`px-2.5 py-0.5 rounded-[8px] text-[11px] font-mono transition-colors ${
                                isSelected
                                  ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-semibold'
                                  : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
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
                  className="flex-1 min-w-0 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono outline-none"
                />
                <button
                  type="button"
                  disabled={aiApiKey.length === 0}
                  aria-label={showApiKey ? t('ai.hideKey') : t('ai.showKey')}
                  aria-pressed={showApiKey && aiApiKey.length > 0}
                  title={showApiKey ? t('ai.hideKey') : t('ai.showKey')}
                  onClick={() => setShowApiKey((v) => !v)}
                  className="p-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-chrome-muted hover:text-chrome disabled:opacity-40 disabled:cursor-not-allowed shrink-0"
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
                    className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[11px] font-medium shrink-0"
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
                      ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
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
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium disabled:opacity-50"
              >
                {testingConnection ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin text-[var(--aether-tonal-indigo)]" />
                ) : (
                  <CheckCircle2 className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
                )}
                {t('ai.testConnection')}
              </button>
              <button
                type="submit"
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95"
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
              className="flex items-center justify-between gap-3 px-3.5 py-2.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]"
            >
              <div className="min-w-0 flex-1">
                <div className="text-[12px] font-semibold truncate flex items-center gap-1.5">
                  <PanelLeft className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)] shrink-0" />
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

        <form onSubmit={handleAddSidebarApp} className="pt-2 border-t border-[var(--aether-border)] space-y-2">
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
              className="px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] outline-none"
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
              className="px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] outline-none"
            />
          </div>
          {appError && (
            <p className="text-[11px] text-[var(--aether-danger-fg)]">{appError}</p>
          )}
          <button
            type="submit"
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95"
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
              <div className="p-3.5 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] space-y-2">
                <p className="text-[11px] text-chrome-muted">{t('importer.passwordsCsvHint')}</p>

                {showVaultLockedHint && (
                  <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-[12px] bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[var(--aether-warning-fg)] text-[11px] font-medium">
                    <div className="flex items-center gap-2 min-w-0">
                      <Lock className="w-3.5 h-3.5 shrink-0" />
                      <span>{t('importer.vaultLockedHint')}</span>
                    </div>
                    <button
                      type="button"
                      onClick={() => void openInternalPage('vault')}
                      className="px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-chrome text-[11px] font-semibold shrink-0"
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
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-[11px] font-medium disabled:opacity-50"
                  >
                    <FileSpreadsheet className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)]" />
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
                      className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-[11px] font-medium text-chrome-muted hover:text-chrome disabled:opacity-50"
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
                      className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11px] font-semibold hover:opacity-95 disabled:opacity-50"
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
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium disabled:opacity-50 shrink-0"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${detectingBrowsers ? 'animate-spin' : ''}`} />
            {t('importer.detectBtn')}
          </button>
        </div>

        {lastImportResult && (
          <div
            className={`p-3 rounded-[14px] text-[12px] space-y-1 ${
              lastImportResult.errors && lastImportResult.errors.length > 0
                ? 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]'
                : 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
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
              <div className="text-[11px] opacity-90">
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
                  className="flex flex-wrap items-center justify-between gap-3 p-3.5 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]"
                >
                  <div className="min-w-0 flex-1">
                    <div className="text-[13px] font-semibold flex items-center gap-2">
                      <Globe className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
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
                    className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-50 shrink-0"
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

        {/* Universal Browser & Password Manager Importer Cards */}
        <div className="pt-3 border-t border-[var(--aether-border)] space-y-2.5">
          <div className="font-mono text-[10.5px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
            {t('importer.title')} · Universal Sources
          </div>
          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2.5">
            {UNIVERSAL_IMPORT_SOURCES.map((source) => {
              const busy = importingBrowserId === source.id;
              return (
                <div
                  key={source.id}
                  data-importer-source={source.id}
                  className="flex items-center justify-between gap-2.5 p-3 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]"
                >
                  <div className="min-w-0 flex-1">
                    <div className="text-[12.5px] font-semibold text-chrome flex items-center gap-1.5">
                      {source.kind === 'vault' ? (
                        <KeyRound className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)] shrink-0" />
                      ) : (
                        <Globe className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
                      )}
                      <span className="truncate">{source.name}</span>
                    </div>
                    <div className="text-[10.5px] text-chrome-muted truncate mt-0.5">
                      {source.summary}
                    </div>
                  </div>
                  <button
                    type="button"
                    disabled={
                      busy ||
                      importingBrowserId !== null ||
                      (source.kind === 'browser' && !canImportBrowser)
                    }
                    onClick={() => {
                      if (source.kind === 'vault') {
                        setImportPasswordsCsv(true);
                        if (passwordsCsvText.trim()) {
                          void handleRunImport(source.id, true);
                        } else {
                          csvInputRef.current?.click();
                        }
                      } else {
                        void handleRunImport(source.id, false);
                      }
                    }}
                    className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-[10px] bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-[11px] font-semibold text-chrome shrink-0 disabled:opacity-45"
                  >
                    {busy ? (
                      <Loader2 className="w-3 h-3 animate-spin" />
                    ) : (
                      <FileSpreadsheet className="w-3 h-3 text-[var(--aether-tonal-indigo)]" />
                    )}
                    <span>{source.kind === 'vault' ? t('importer.csvTag').replace(/[()]/g, '') : t('importer.importBtn')}</span>
                  </button>
                </div>
              );
            })}
          </div>
        </div>
      </SettingCard>
    </>
  );
};
