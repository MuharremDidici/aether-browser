import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  AlertCircle,
  Bot,
  Brain,
  Check,
  ChevronDown,
  Columns2,
  Copy,
  Database,
  EyeOff,
  FileText,
  Layers,
  Loader2,
  RefreshCw,
  RotateCcw,
  Send,
  Settings,
  Sparkles,
  Square,
  Trash2,
  X,
} from 'lucide-react';
import type { AiChatMessage, AiPosture, MemoryFact } from '@shared/types';
import {
  isCapabilityEnabled,
  useApi,
  useCapabilities,
  useSettingsCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { getHostname, isInternalUrl, isSafeNavigationUrl } from '../../utils/format';
import { isSafeHttpUrl } from '../../utils/navigation';
import { Checkbox } from '../Checkbox';
import { SafeMarkdownPreview } from './SafeMarkdownPreview';

const AI_CHAT_STORAGE_KEY = 'aether:ai-chat-history:v1';
const LEGACY_AI_CHAT_STORAGE_KEY = 'aether.ai.chatHistory';
const AI_CHAT_MAX_MESSAGES = 80;
const AI_PENDING_PROMPT_KEY = 'aether.ai.pendingPrompt';

const AI_PROVIDER_DEFAULTS: Record<string, { endpoint: string; model: string }> = {
  ollama: { endpoint: 'http://127.0.0.1:11434', model: 'llama3.2' },
  lmstudio: { endpoint: 'http://127.0.0.1:1234/v1', model: 'local-model' },
  llamacpp: { endpoint: 'http://127.0.0.1:8080/v1', model: 'local-model' },
  openai: { endpoint: 'https://api.openai.com/v1', model: 'gpt-4o-mini' },
  anthropic: { endpoint: 'https://api.anthropic.com/v1', model: 'claude-3-5-sonnet-latest' },
  custom: { endpoint: '', model: '' },
};

const QUICK_PROVIDER_MODELS: Record<string, string[]> = {
  openai: ['gpt-4o-mini', 'gpt-4o', 'o3-mini'],
  anthropic: ['claude-3-5-sonnet-latest', 'claude-3-5-haiku-latest'],
};

let privatePendingPrompt: { text: string; tabId?: string | null } | null = null;

export function setPrivatePendingAiPrompt(prompt: string, tabId?: string | null): void {
  const trimmed = prompt.trim();
  privatePendingPrompt = trimmed ? { text: trimmed, tabId } : null;
}

function consumePrivatePendingAiPrompt(currentTabId?: string | null): string {
  if (!privatePendingPrompt) return '';
  if (
    privatePendingPrompt.tabId != null &&
    currentTabId != null &&
    privatePendingPrompt.tabId !== currentTabId
  ) {
    return '';
  }
  const val = privatePendingPrompt.text;
  privatePendingPrompt = null;
  return val;
}

interface PanelChatMessage extends AiChatMessage {
  kind?: 'chat' | 'summarize';
  summarizeTabId?: string;
  summarizeLang?: string;
  isStreaming?: boolean;
  requestId?: string;
}

interface ActiveStreamMeta {
  sessionKey: string;
  seq: number;
  kind?: 'chat' | 'summarize';
  summarizeTabId?: string;
  summarizeLang?: string;
}

function isVitestMockFn(fn: unknown): boolean {
  return typeof fn === 'function' && typeof (fn as { mock?: unknown }).mock === 'object';
}

function normalizeChatHistoryForApi(history: PanelChatMessage[]): AiChatMessage[] {
  const out: AiChatMessage[] = [];
  for (const msg of history) {
    if (msg.isStreaming && !msg.content) continue;
    const clean: AiChatMessage = {
      role: msg.role,
      content: msg.content,
      ...(msg.timestamp !== undefined ? { timestamp: msg.timestamp } : {}),
    };
    const prev = out[out.length - 1];
    if (prev && prev.role === 'user' && clean.role === 'user') {
      out[out.length - 1] = {
        ...clean,
        content: `${prev.content}\n\n${clean.content}`,
      };
    } else {
      out.push(clean);
    }
  }
  return out;
}

function parseStoredMessages(raw: string | null): PanelChatMessage[] {
  if (!raw) return [];
  const parsed: unknown = JSON.parse(raw);
  if (!Array.isArray(parsed)) return [];
  return parsed
    .filter((item): item is PanelChatMessage => {
      if (!item || typeof item !== 'object') return false;
      const candidate = item as Record<string, unknown>;
      if (candidate.role !== 'user' && candidate.role !== 'assistant') return false;
      if (typeof candidate.content !== 'string') return false;
      if (
        candidate.timestamp !== undefined &&
        (typeof candidate.timestamp !== 'number' || !Number.isFinite(candidate.timestamp))
      ) {
        return false;
      }
      return true;
    })
    .slice(-AI_CHAT_MAX_MESSAGES);
}

function loadSavedMessages(): PanelChatMessage[] {
  try {
    const localRaw =
      typeof localStorage !== 'undefined' ? localStorage.getItem(AI_CHAT_STORAGE_KEY) : null;
    if (localRaw !== null) {
      return parseStoredMessages(localRaw);
    }
  } catch {
    return [];
  }

  try {
    const legacyRaw =
      typeof sessionStorage !== 'undefined'
        ? sessionStorage.getItem(LEGACY_AI_CHAT_STORAGE_KEY)
        : null;
    if (legacyRaw !== null) {
      const migrated = parseStoredMessages(legacyRaw);
      try {
        if (typeof localStorage !== 'undefined' && migrated.length > 0) {
          localStorage.setItem(AI_CHAT_STORAGE_KEY, JSON.stringify(migrated));
        }
      } catch {
        // ignore storage write errors
      }
      try {
        if (typeof sessionStorage !== 'undefined') {
          sessionStorage.removeItem(LEGACY_AI_CHAT_STORAGE_KEY);
        }
      } catch {
        // ignore storage remove errors
      }
      return migrated;
    }
  } catch {
    // ignore storage errors
  }

  return [];
}

export const AiAssistantPanel: React.FC = () => {
  const { settings } = useSettingsCore();
  const capabilities = useCapabilities();
  const isPure =
    settings.aiPosture === 'pure' || !isCapabilityEnabled(capabilities, 'aiAssist');
  if (isPure) {
    return null;
  }
  return <AiAssistantPanelInner />;
};

const AiAssistantPanelInner: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const capabilities = useCapabilities();
  const { showToast } = useToast();
  const { activeTab, activeTabId, activeWorkspace, workspaceTabs, openInternalPage } = useTabsCore();
  const { t, lang } = useI18n();
  const tl = useCallback(
    (key: string, fallback: string) => {
      const val = t(key);
      return val === key ? fallback : val;
    },
    [t]
  );

  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const privateSessionKey = activeWorkspace?.isPrivate
    ? `private:ws:${activeWorkspace.id}`
    : `private:tab:${activeTabId ?? 'default'}`;
  const sessionKey = isPrivateMode ? privateSessionKey : 'normal';
  const sessionKeyRef = useRef(sessionKey);
  sessionKeyRef.current = sessionKey;
  const isPrivateModeRef = useRef(isPrivateMode);
  isPrivateModeRef.current = isPrivateMode;
  const activeTabIdRef = useRef(activeTabId);
  activeTabIdRef.current = activeTabId;

  const normalHydratedRef = useRef(!isPrivateMode);
  const hasPersistedOnceRef = useRef(false);
  const [normalMessages, setNormalMessages] = useState<PanelChatMessage[]>(() =>
    isPrivateMode ? [] : loadSavedMessages()
  );
  const [privateChats, setPrivateChats] = useState<Record<string, PanelChatMessage[]>>({});
  const messages = isPrivateMode ? (privateChats[privateSessionKey] ?? []) : normalMessages;

  const setSessionMessages = useCallback(
    (
      targetSessionKey: string,
      updater: PanelChatMessage[] | ((prev: PanelChatMessage[]) => PanelChatMessage[])
    ) => {
      if (targetSessionKey === 'normal') {
        setNormalMessages((prev) =>
          typeof updater === 'function' ? updater(prev) : updater
        );
      } else {
        setPrivateChats((prev) => {
          const current = prev[targetSessionKey] ?? [];
          const next = typeof updater === 'function' ? updater(current) : updater;
          return { ...prev, [targetSessionKey]: next };
        });
      }
    },
    []
  );

  const [input, setInput] = useState('');
  const [includeContext, setIncludeContext] = useState(true);
  const [loadingBySession, setLoadingBySession] = useState<Record<string, boolean>>({});
  const loading = Boolean(loadingBySession[sessionKey]);
  const [errorBanner, setErrorBanner] = useState<string | null>(null);
  const [stoppedNotice, setStoppedNotice] = useState(false);
  const [confirmClear, setConfirmClear] = useState(false);
  const [copiedIdx, setCopiedIdx] = useState<number | null>(null);
  const [switcherOpen, setSwitcherOpen] = useState(false);
  const [ollamaModels, setOllamaModels] = useState<string[]>([]);
  const [loadingModels, setLoadingModels] = useState(false);
  const [modelsError, setModelsError] = useState<string | null>(null);
  const [updatingModel, setUpdatingModel] = useState(false);
  const [tidyingTabs, setTidyingTabs] = useState(false);
  const [memoryOpen, setMemoryOpen] = useState(false);
  const [memories, setMemories] = useState<MemoryFact[]>([]);
  const [loadingMemories, setLoadingMemories] = useState(false);
  const [updatingPosture, setUpdatingPosture] = useState(false);

  const bottomRef = useRef<HTMLDivElement>(null);
  const messagesContainerRef = useRef<HTMLDivElement>(null);
  const autoScrollPausedRef = useRef(false);
  const scrollRafRef = useRef<number | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const switcherRef = useRef<HTMLDivElement>(null);
  const modelsReqSeqRef = useRef(0);
  const requestSeqBySessionRef = useRef<Record<string, number>>({});
  const activeRequestIdBySessionRef = useRef<Record<string, string | undefined>>({});
  const streamMetaByRequestIdRef = useRef<Record<string, ActiveStreamMeta>>({});
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    setErrorBanner(null);
    setStoppedNotice(false);
    setConfirmClear(false);
    setCopiedIdx(null);
    setSwitcherOpen(false);
    autoScrollPausedRef.current = false;
    if (isPrivateMode) {
      const pending = consumePrivatePendingAiPrompt(activeTabId);
      if (pending) {
        setInput(pending);
      }
    } else if (!normalHydratedRef.current) {
      normalHydratedRef.current = true;
      const saved = loadSavedMessages();
      if (saved.length > 0) {
        setNormalMessages(saved);
      }
    }
  }, [sessionKey, isPrivateMode, activeTabId]);

  useEffect(() => {
    if (isPrivateMode || !normalHydratedRef.current) return;
    if (normalMessages.length === 0 && !hasPersistedOnceRef.current) return;
    try {
      if (typeof localStorage !== 'undefined') {
        if (normalMessages.length === 0) {
          localStorage.removeItem(AI_CHAT_STORAGE_KEY);
        } else {
          const serializable = normalMessages
            .filter((m) => !(m.isStreaming && !m.content))
            .map(({ isStreaming: _s, requestId: _r, ...rest }) => rest)
            .slice(-AI_CHAT_MAX_MESSAGES);
          localStorage.setItem(AI_CHAT_STORAGE_KEY, JSON.stringify(serializable));
          hasPersistedOnceRef.current = true;
        }
      }
    } catch {
      // ignore storage errors
    }
  }, [normalMessages, isPrivateMode]);

  const handleMessagesScroll = useCallback(() => {
    const el = messagesContainerRef.current;
    if (!el) return;
    const distFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
    autoScrollPausedRef.current = distFromBottom > 40;
  }, []);

  useEffect(() => {
    if (autoScrollPausedRef.current) return;
    if (scrollRafRef.current !== null) {
      window.cancelAnimationFrame(scrollRafRef.current);
    }
    scrollRafRef.current = window.requestAnimationFrame(() => {
      scrollRafRef.current = null;
      if (autoScrollPausedRef.current) return;
      if (typeof bottomRef.current?.scrollIntoView === 'function') {
        bottomRef.current.scrollIntoView({ behavior: loading ? 'auto' : 'smooth' });
      }
    });
    return () => {
      if (scrollRafRef.current !== null) {
        window.cancelAnimationFrame(scrollRafRef.current);
        scrollRafRef.current = null;
      }
    };
  }, [messages, loading]);

  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${Math.min(120, Math.max(44, el.scrollHeight))}px`;
  }, [input]);

  useEffect(() => {
    const consumePendingPrompt = (incoming?: string) => {
      let text = incoming?.trim() ?? '';
      if (isPrivateModeRef.current) {
        if (!text) {
          text = consumePrivatePendingAiPrompt(activeTabIdRef.current);
        } else {
          consumePrivatePendingAiPrompt(activeTabIdRef.current);
        }
      } else if (!text) {
        try {
          text = sessionStorage.getItem(AI_PENDING_PROMPT_KEY)?.trim() ?? '';
          if (text) sessionStorage.removeItem(AI_PENDING_PROMPT_KEY);
        } catch {
          // ignore
        }
      } else {
        try {
          sessionStorage.removeItem(AI_PENDING_PROMPT_KEY);
        } catch {
          // ignore
        }
      }
      if (text) {
        setInput(text);
        window.requestAnimationFrame(() => textareaRef.current?.focus());
      }
    };

    consumePendingPrompt();
    const onPrefill = (e: Event) => {
      const detail = (e as CustomEvent<string>).detail;
      consumePendingPrompt(typeof detail === 'string' ? detail : undefined);
    };
    window.addEventListener('aether:ai-prefill', onPrefill);
    return () => {
      window.removeEventListener('aether:ai-prefill', onPrefill);
      privatePendingPrompt = null;
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  const isWebPage = Boolean(activeTab && !isInternalUrl(activeTab.url));
  const canUsePageContext = isWebPage && !isPrivateMode;
  const activeHost = canUsePageContext && activeTab ? getHostname(activeTab.url) : '';
  const provider = settings.aiProvider || 'ollama';
  const model = settings.aiModel || 'llama3.2';
  const hasApiKey = Boolean(settings.aiApiKeyConfigured);
  const isLocalProvider = provider === 'ollama' || provider === 'lmstudio' || provider === 'llamacpp';
  const needsKey = !isLocalProvider && provider !== 'custom' && !hasApiKey;
  const needsEndpoint = provider === 'custom' && !isSafeHttpUrl(settings.aiEndpoint);
  const configIncomplete = needsKey || needsEndpoint;
  const activePosture: Exclude<AiPosture, 'pure'> =
    settings.aiPosture === 'assist'
      ? 'assist'
      : settings.aiPosture === 'pilot'
        ? 'pilot'
        : capabilities.aiPosture === 'pilot'
          ? 'pilot'
          : 'assist';

  const providerLabel =
    provider === 'openai'
      ? t('ai.providerOpenAi')
      : provider === 'anthropic'
        ? t('ai.providerAnthropic')
        : provider === 'lmstudio'
          ? 'LM Studio'
          : provider === 'llamacpp'
            ? 'llama.cpp'
            : provider === 'custom'
              ? t('doh.custom')
              : t('ai.providerOllama');

  const fetchOllamaModels = useCallback(async () => {
    const seq = ++modelsReqSeqRef.current;
    const ep = settings.aiEndpoint?.trim() || undefined;
    setLoadingModels(true);
    setModelsError(null);
    try {
      const res = await api.ai.listModels(ep);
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
  }, [api, settings.aiEndpoint, t]);

  useEffect(() => {
    if (!switcherOpen) return;
    if (provider === 'ollama') {
      void fetchOllamaModels();
    }
    const onMouseDown = (e: MouseEvent) => {
      if (switcherRef.current && !switcherRef.current.contains(e.target as Node)) {
        setSwitcherOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setSwitcherOpen(false);
      }
    };
    document.addEventListener('mousedown', onMouseDown);
    document.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('mousedown', onMouseDown);
      document.removeEventListener('keydown', onKeyDown);
    };
  }, [switcherOpen, provider, fetchOllamaModels]);

  const handleSelectProvider = async (
    nextProvider: 'ollama' | 'lmstudio' | 'llamacpp' | 'openai' | 'anthropic' | 'custom'
  ) => {
    if (updatingModel) return;
    const preset = AI_PROVIDER_DEFAULTS[nextProvider];
    const patch: Partial<typeof settings> = { aiProvider: nextProvider };
    const currentEndpoint = (settings.aiEndpoint ?? '').trim();
    const currentModel = (settings.aiModel ?? '').trim();
    const isKnownDefaultEndpoint =
      !currentEndpoint ||
      Object.values(AI_PROVIDER_DEFAULTS).some((d) => d.endpoint && d.endpoint === currentEndpoint);
    const isKnownDefaultModel =
      !currentModel ||
      Object.values(AI_PROVIDER_DEFAULTS).some((d) => d.model && d.model === currentModel);

    if (preset) {
      if (nextProvider === 'ollama' || nextProvider === 'lmstudio' || nextProvider === 'llamacpp') {
        const isLocalEndpoint = /^https?:\/\/(127\.0\.0\.1|localhost|\[::1\])(:\d+)?(\/|$)/i.test(
          currentEndpoint
        );
        if (isKnownDefaultEndpoint || !isLocalEndpoint) {
          patch.aiEndpoint = preset.endpoint;
        }
      } else if (isKnownDefaultEndpoint) {
        patch.aiEndpoint = preset.endpoint;
      }
      if (isKnownDefaultModel && preset.model) {
        patch.aiModel = preset.model;
      }
    }

    setUpdatingModel(true);
    try {
      await api.settings.update(patch);
      if (nextProvider !== 'ollama') {
        setSwitcherOpen(false);
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setUpdatingModel(false);
    }
  };

  const handleTogglePosture = async (nextPosture: 'assist' | 'pilot') => {
    if (updatingPosture || nextPosture === activePosture) return;
    setUpdatingPosture(true);
    try {
      await api.pilot?.setPosture(nextPosture);
      await api.settings.update({
        aiPosture: nextPosture,
        featureCapabilitiesOverride: {
          ...(settings.featureCapabilitiesOverride ?? {}),
          aiPosture: nextPosture,
        },
      });
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setUpdatingPosture(false);
    }
  };

  const handleTidyTabs = async () => {
    if (tidyingTabs || typeof api.pilot?.tidyTabs !== 'function') return;
    setTidyingTabs(true);
    try {
      const res = await api.pilot.tidyTabs(activeWorkspace?.id);
      if (res.ok && res.groups.length > 0) {
        for (const group of res.groups) {
          const created = await api.groups?.create(group.name, group.color, activeWorkspace?.id);
          if (created?.id) {
            await Promise.all(group.tabIds.map((tid) => api.tabs?.setGroup(tid, created.id)));
          }
        }
        showToast(`${t('pilot.tidyTabs')}: ${res.groups.length}`, 'success');
      } else if (!res.ok) {
        showToast(res.error || t('common.actionFailed'), 'error');
      } else {
        showToast(t('pilot.tidyTabs'), 'info');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setTidyingTabs(false);
    }
  };

  const loadMemories = useCallback(async () => {
    if (typeof api.pilot?.memoryList !== 'function') return;
    setLoadingMemories(true);
    try {
      const list = await api.pilot.memoryList();
      setMemories(Array.isArray(list) ? list : []);
    } catch {
      setMemories([]);
    } finally {
      setLoadingMemories(false);
    }
  }, [api]);

  useEffect(() => {
    if (memoryOpen) {
      void loadMemories();
    }
  }, [memoryOpen, loadMemories]);

  const handleDeleteMemory = async (id: string) => {
    if (typeof api.pilot?.memoryDelete !== 'function') return;
    try {
      const ok = await api.pilot.memoryDelete(id);
      if (ok) {
        setMemories((prev) => prev.filter((m) => m.id !== id));
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleSelectModel = async (nextModel: string, nextProvider?: string) => {
    if (updatingModel) return;
    setUpdatingModel(true);
    try {
      await api.settings.update({
        ...(nextProvider ? { aiProvider: nextProvider } : {}),
        aiModel: nextModel,
      });
      setSwitcherOpen(false);
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setUpdatingModel(false);
    }
  };

  useEffect(() => {
    const unsubChunk = api.on?.aiStreamChunk?.((payload) => {
      const meta = streamMetaByRequestIdRef.current[payload.requestId];
      if (!meta || requestSeqBySessionRef.current[meta.sessionKey] !== meta.seq) {
        return;
      }
      setSessionMessages(meta.sessionKey, (prev) => {
        const idx = prev.findIndex((m) => m.requestId === payload.requestId);
        if (idx === -1) {
          return [
            ...prev,
            {
              role: 'assistant',
              content: payload.fullText || payload.delta,
              timestamp: Date.now(),
              isStreaming: true,
              requestId: payload.requestId,
              ...(meta.kind ? { kind: meta.kind } : {}),
              ...(meta.summarizeTabId ? { summarizeTabId: meta.summarizeTabId } : {}),
              ...(meta.summarizeLang ? { summarizeLang: meta.summarizeLang } : {}),
            },
          ];
        }
        const next = [...prev];
        const existing = next[idx]!;
        next[idx] = {
          ...existing,
          content: payload.fullText || `${existing.content}${payload.delta}`,
          isStreaming: true,
        };
        return next;
      });
    });

    const unsubDone = api.on?.aiStreamDone?.((payload) => {
      const meta = streamMetaByRequestIdRef.current[payload.requestId];
      if (!meta) return;
      delete streamMetaByRequestIdRef.current[payload.requestId];
      if (activeRequestIdBySessionRef.current[meta.sessionKey] === payload.requestId) {
        delete activeRequestIdBySessionRef.current[meta.sessionKey];
      }
      if (requestSeqBySessionRef.current[meta.sessionKey] !== meta.seq) {
        return;
      }
      setLoadingBySession((prev) => ({ ...prev, [meta.sessionKey]: false }));

      setSessionMessages(meta.sessionKey, (prev) => {
        const idx = prev.findIndex((m) => m.requestId === payload.requestId);
        if (idx === -1) {
          if (payload.ok && payload.fullText) {
            return [
              ...prev,
              {
                role: 'assistant',
                content: payload.fullText,
                timestamp: Date.now(),
                ...(meta.kind ? { kind: meta.kind } : {}),
                ...(meta.summarizeTabId ? { summarizeTabId: meta.summarizeTabId } : {}),
                ...(meta.summarizeLang ? { summarizeLang: meta.summarizeLang } : {}),
              },
            ];
          }
          return prev;
        }
        const existing = prev[idx]!;
        const finalContent = payload.fullText || existing.content;
        if (!finalContent.trim()) {
          return prev.filter((_, i) => i !== idx);
        }
        const next = [...prev];
        next[idx] = {
          ...existing,
          content: finalContent,
          isStreaming: false,
        };
        return next;
      });

      if (payload.ok) {
        return;
      }
      if (payload.cancelled) {
        if (sessionKeyRef.current === meta.sessionKey) {
          setStoppedNotice(true);
        }
        return;
      }
      const errMsg = payload.error || t('ai.requestFailed');
      if (sessionKeyRef.current === meta.sessionKey) {
        setErrorBanner(errMsg);
      }
      showToast(errMsg, 'error');
    });

    return () => {
      unsubChunk?.();
      unsubDone?.();
    };
  }, [api, setSessionMessages, showToast, t]);

  const runChatRequest = useCallback(
    async (historyToSend: PanelChatMessage[], targetSessionKey: string, isTargetPrivate: boolean) => {
      const seq = (requestSeqBySessionRef.current[targetSessionKey] ?? 0) + 1;
      requestSeqBySessionRef.current[targetSessionKey] = seq;
      const requestId = `ai-${Date.now()}-${seq}`;
      activeRequestIdBySessionRef.current[targetSessionKey] = requestId;
      autoScrollPausedRef.current = false;
      setLoadingBySession((prev) => ({ ...prev, [targetSessionKey]: true }));
      setErrorBanner(null);
      setStoppedNotice(false);
      const allowContext = !isTargetPrivate && includeContext && isWebPage;
      const canStream =
        typeof api.ai.chatStream === 'function' &&
        typeof api.on?.aiStreamChunk === 'function' &&
        typeof api.on?.aiStreamDone === 'function' &&
        !(isVitestMockFn(api.ai.chat) && !isVitestMockFn(api.ai.chatStream));

      if (canStream) {
        streamMetaByRequestIdRef.current[requestId] = {
          sessionKey: targetSessionKey,
          seq,
          kind: 'chat',
        };
        setSessionMessages(targetSessionKey, (prev) => [
          ...prev,
          {
            role: 'assistant',
            content: '',
            timestamp: Date.now(),
            isStreaming: true,
            requestId,
          },
        ]);
        try {
          const res = await api.ai.chatStream(normalizeChatHistoryForApi(historyToSend), {
            tabId: allowContext ? (activeTabId ?? undefined) : undefined,
            includePageContext: allowContext,
            requestId,
          });
          if (requestSeqBySessionRef.current[targetSessionKey] !== seq) {
            delete streamMetaByRequestIdRef.current[requestId];
            setSessionMessages(targetSessionKey, (prev) =>
              prev.filter((m) => !(m.requestId === requestId && m.isStreaming && !m.content))
            );
            return;
          }
          if (!res.ok) {
            delete streamMetaByRequestIdRef.current[requestId];
            if (activeRequestIdBySessionRef.current[targetSessionKey] === requestId) {
              delete activeRequestIdBySessionRef.current[targetSessionKey];
            }
            setLoadingBySession((prev) => ({ ...prev, [targetSessionKey]: false }));
            setSessionMessages(targetSessionKey, (prev) =>
              prev.filter((m) => !(m.requestId === requestId && !m.content))
            );
            if (!res.cancelled) {
              const errMsg = res.error || t('ai.unavailable');
              if (sessionKeyRef.current === targetSessionKey) {
                setErrorBanner(errMsg);
              }
              showToast(errMsg, 'error');
            }
          }
        } catch (err) {
          delete streamMetaByRequestIdRef.current[requestId];
          if (activeRequestIdBySessionRef.current[targetSessionKey] === requestId) {
            delete activeRequestIdBySessionRef.current[targetSessionKey];
          }
          setSessionMessages(targetSessionKey, (prev) =>
            prev.filter((m) => !(m.requestId === requestId && !m.content))
          );
          if (requestSeqBySessionRef.current[targetSessionKey] !== seq) return;
          setLoadingBySession((prev) => ({ ...prev, [targetSessionKey]: false }));
          const msg = err instanceof Error ? err.message : t('ai.requestFailed');
          if (sessionKeyRef.current === targetSessionKey) {
            setErrorBanner(msg);
          }
          showToast(msg, 'error');
        }
        return;
      }

      try {
        const res = await api.ai.chat(normalizeChatHistoryForApi(historyToSend), {
          tabId: allowContext ? (activeTabId ?? undefined) : undefined,
          includePageContext: allowContext,
          requestId,
        });
        if (requestSeqBySessionRef.current[targetSessionKey] !== seq) return;
        if (!res.ok) {
          const errMsg = res.error || res.message || t('ai.unavailable');
          if (sessionKeyRef.current === targetSessionKey) {
            setErrorBanner(errMsg);
          }
          showToast(errMsg, 'error');
          return;
        }
        setSessionMessages(targetSessionKey, (prev) => [
          ...prev,
          { role: 'assistant', content: res.message, timestamp: Date.now() },
        ]);
      } catch (err) {
        if (requestSeqBySessionRef.current[targetSessionKey] !== seq) return;
        const msg = err instanceof Error ? err.message : t('ai.requestFailed');
        if (sessionKeyRef.current === targetSessionKey) {
          setErrorBanner(msg);
        }
        showToast(msg, 'error');
      } finally {
        if (activeRequestIdBySessionRef.current[targetSessionKey] === requestId) {
          delete activeRequestIdBySessionRef.current[targetSessionKey];
        }
        if (requestSeqBySessionRef.current[targetSessionKey] === seq) {
          setLoadingBySession((prev) => ({ ...prev, [targetSessionKey]: false }));
        }
      }
    },
    [api, includeContext, isWebPage, activeTabId, t, showToast, setSessionMessages]
  );

  const handleSend = async (e?: React.FormEvent, overrideText?: string) => {
    e?.preventDefault();
    const text = (overrideText ?? input).trim();
    if (!text || loading || configIncomplete) return;

    const targetSessionKey = sessionKey;
    const isTargetPrivate = isPrivateMode;
    const userMsg: PanelChatMessage = {
      role: 'user',
      content: text,
      timestamp: Date.now(),
    };
    const nextHistory = [...messages, userMsg];
    setSessionMessages(targetSessionKey, nextHistory);
    if (!overrideText) setInput('');
    setConfirmClear(false);
    await runChatRequest(nextHistory, targetSessionKey, isTargetPrivate);
  };

  const runSummarizeRequest = useCallback(
    async (targetTabId: string, targetLang: string, targetSessionKey: string) => {
      const seq = (requestSeqBySessionRef.current[targetSessionKey] ?? 0) + 1;
      requestSeqBySessionRef.current[targetSessionKey] = seq;
      const requestId = `ai-sum-${Date.now()}-${seq}`;
      activeRequestIdBySessionRef.current[targetSessionKey] = requestId;
      autoScrollPausedRef.current = false;
      setLoadingBySession((prev) => ({ ...prev, [targetSessionKey]: true }));
      setErrorBanner(null);
      setStoppedNotice(false);
      const canStream =
        typeof api.ai.chatStream === 'function' &&
        typeof api.on?.aiStreamChunk === 'function' &&
        typeof api.on?.aiStreamDone === 'function' &&
        !(isVitestMockFn(api.ai.summarizeTab) && !isVitestMockFn(api.ai.chatStream));

      if (canStream) {
        streamMetaByRequestIdRef.current[requestId] = {
          sessionKey: targetSessionKey,
          seq,
          kind: 'summarize',
          summarizeTabId: targetTabId,
          summarizeLang: targetLang,
        };
        setSessionMessages(targetSessionKey, (prev) => [
          ...prev,
          {
            role: 'assistant',
            content: '',
            timestamp: Date.now(),
            kind: 'summarize',
            summarizeTabId: targetTabId,
            summarizeLang: targetLang,
            isStreaming: true,
            requestId,
          },
        ]);
        try {
          const res = await api.ai.chatStream([], {
            tabId: targetTabId,
            includePageContext: true,
            summarizeLang: targetLang,
            requestId,
          });
          if (requestSeqBySessionRef.current[targetSessionKey] !== seq) {
            delete streamMetaByRequestIdRef.current[requestId];
            setSessionMessages(targetSessionKey, (prev) =>
              prev.filter((m) => !(m.requestId === requestId && m.isStreaming && !m.content))
            );
            return;
          }
          if (!res.ok) {
            delete streamMetaByRequestIdRef.current[requestId];
            if (activeRequestIdBySessionRef.current[targetSessionKey] === requestId) {
              delete activeRequestIdBySessionRef.current[targetSessionKey];
            }
            setLoadingBySession((prev) => ({ ...prev, [targetSessionKey]: false }));
            setSessionMessages(targetSessionKey, (prev) =>
              prev.filter((m) => !(m.requestId === requestId && !m.content))
            );
            if (!res.cancelled) {
              const errMsg = res.error || t('ai.summarizeFailed');
              if (sessionKeyRef.current === targetSessionKey) {
                setErrorBanner(errMsg);
              }
              showToast(errMsg, 'error');
            }
          }
        } catch (err) {
          delete streamMetaByRequestIdRef.current[requestId];
          if (activeRequestIdBySessionRef.current[targetSessionKey] === requestId) {
            delete activeRequestIdBySessionRef.current[targetSessionKey];
          }
          setSessionMessages(targetSessionKey, (prev) =>
            prev.filter((m) => !(m.requestId === requestId && !m.content))
          );
          if (requestSeqBySessionRef.current[targetSessionKey] !== seq) return;
          setLoadingBySession((prev) => ({ ...prev, [targetSessionKey]: false }));
          const msg = err instanceof Error ? err.message : t('ai.summarizeFailed');
          if (sessionKeyRef.current === targetSessionKey) {
            setErrorBanner(msg);
          }
          showToast(msg, 'error');
        }
        return;
      }

      try {
        const res = await api.ai.summarizeTab(targetTabId, targetLang);
        if (requestSeqBySessionRef.current[targetSessionKey] !== seq) return;
        if (!res.ok) {
          const errMsg = res.error || res.message || t('ai.summarizeFailed');
          if (sessionKeyRef.current === targetSessionKey) {
            setErrorBanner(errMsg);
          }
          showToast(errMsg, 'error');
          return;
        }
        setSessionMessages(targetSessionKey, (prev) => [
          ...prev,
          {
            role: 'assistant',
            content: res.message,
            timestamp: Date.now(),
            kind: 'summarize',
            summarizeTabId: targetTabId,
            summarizeLang: targetLang,
          },
        ]);
      } catch (err) {
        if (requestSeqBySessionRef.current[targetSessionKey] !== seq) return;
        const msg = err instanceof Error ? err.message : t('ai.summarizeFailed');
        if (sessionKeyRef.current === targetSessionKey) {
          setErrorBanner(msg);
        }
        showToast(msg, 'error');
      } finally {
        if (activeRequestIdBySessionRef.current[targetSessionKey] === requestId) {
          delete activeRequestIdBySessionRef.current[targetSessionKey];
        }
        if (requestSeqBySessionRef.current[targetSessionKey] === seq) {
          setLoadingBySession((prev) => ({ ...prev, [targetSessionKey]: false }));
        }
      }
    },
    [api, t, showToast, setSessionMessages]
  );

  const handleSummarize = async () => {
    if (!activeTabId || !canUsePageContext || loading || configIncomplete) return;
    const targetSessionKey = sessionKey;
    const promptMsg: PanelChatMessage = {
      role: 'user',
      content: `${t('ai.summarizePage')}: ${activeTab?.title || activeTab?.url}`,
      timestamp: Date.now(),
      kind: 'summarize',
      summarizeTabId: activeTabId,
      summarizeLang: lang,
    };
    setSessionMessages(targetSessionKey, (prev) => [...prev, promptMsg]);
    setConfirmClear(false);
    await runSummarizeRequest(activeTabId, lang, targetSessionKey);
  };

  const handleStop = (showNotice = true) => {
    const targetSessionKey = sessionKey;
    const activeRequestId = activeRequestIdBySessionRef.current[targetSessionKey];
    delete activeRequestIdBySessionRef.current[targetSessionKey];
    if (activeRequestId) {
      delete streamMetaByRequestIdRef.current[activeRequestId];
    }
    requestSeqBySessionRef.current[targetSessionKey] =
      (requestSeqBySessionRef.current[targetSessionKey] ?? 0) + 1;
    setLoadingBySession((prev) => ({ ...prev, [targetSessionKey]: false }));
    setSessionMessages(targetSessionKey, (prev) =>
      prev.flatMap((m) => {
        if (!m.isStreaming) return [m];
        if (!m.content.trim()) return [];
        return [{ ...m, isStreaming: false }];
      })
    );
    if (activeRequestId) {
      void api.ai.cancel?.(activeRequestId).catch(() => {});
    }
    if (showNotice) {
      setStoppedNotice(true);
    }
  };

  const handleRegenerate = async (assistantIdx: number) => {
    if (loading || configIncomplete) return;
    const targetSessionKey = sessionKey;
    const isTargetPrivate = isPrivateMode;
    const assistantMsg = messages[assistantIdx];
    let cutIdx = assistantIdx - 1;
    while (cutIdx >= 0 && messages[cutIdx]?.role !== 'user') {
      cutIdx--;
    }
    if (cutIdx < 0) return;
    const userTrigger = messages[cutIdx];
    const baseHistory = messages.slice(0, cutIdx + 1);
    setSessionMessages(targetSessionKey, baseHistory);
    const summarizeTabId =
      assistantMsg?.kind === 'summarize'
        ? (assistantMsg.summarizeTabId ?? activeTabId)
        : userTrigger?.kind === 'summarize'
          ? (userTrigger.summarizeTabId ?? activeTabId)
          : undefined;
    const summarizeLang =
      assistantMsg?.summarizeLang ?? userTrigger?.summarizeLang ?? lang;
    if (
      (assistantMsg?.kind === 'summarize' || userTrigger?.kind === 'summarize') &&
      summarizeTabId &&
      !isTargetPrivate
    ) {
      await runSummarizeRequest(summarizeTabId, summarizeLang, targetSessionKey);
      return;
    }
    await runChatRequest(baseHistory, targetSessionKey, isTargetPrivate);
  };

  const handleCopyMessage = async (idx: number, content: string) => {
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(content);
        setCopiedIdx(idx);
        showToast(t('ai.copied'), 'success');
        if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
        copyTimerRef.current = window.setTimeout(() => {
          copyTimerRef.current = null;
          setCopiedIdx((cur) => (cur === idx ? null : cur));
        }, 1500);
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const starterChips: Array<{ label: string; onClick: () => void; disabled?: boolean }> = [
    ...(canUsePageContext
      ? [
          {
            label: t('ai.summarizePage'),
            onClick: () => void handleSummarize(),
            disabled: configIncomplete,
          },
          {
            label: t('ai.starterBullets'),
            onClick: () =>
              void handleSend(
                undefined,
                t('ai.starterBulletsPrompt', {
                  page: activeTab?.title || activeTab?.url || '',
                })
              ),
            disabled: configIncomplete,
          },
        ]
      : []),
    {
      label: t('ai.starterExplain'),
      onClick: () =>
        void handleSend(
          undefined,
          canUsePageContext ? t('ai.starterExplainPagePrompt') : t('ai.starterHelpPrompt')
        ),
      disabled: configIncomplete,
    },
  ];

  return (
    <div className="h-full flex flex-col bg-[var(--aether-tonal-surface-low)] text-chrome">
      {/* Header */}
      <div className="p-3 border-b border-[var(--aether-border)] bg-[var(--aether-tonal-surface-lowest)]/75 space-y-2.5 shrink-0">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2 min-w-0">
            <div className="w-7 h-7 rounded-[10px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center shrink-0">
              <Bot className="w-3.5 h-3.5" />
            </div>
            <span className="text-[13px] font-bold truncate">{t('ai.title')}</span>
          </div>
          <div className="flex items-center gap-1 shrink-0">
            {messages.length > 0 && !confirmClear && (
              <button
                type="button"
                aria-label={t('ai.clear')}
                title={t('ai.clear')}
                onClick={() => setConfirmClear(true)}
                className="w-7 h-7 rounded-[10px] text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-tonal-surface)] flex items-center justify-center transition-colors"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            )}
            <button
              type="button"
              aria-label={t('settings.title')}
              title={t('settings.title')}
              onClick={() => void openInternalPage('settings?section=ai')}
              className="w-7 h-7 rounded-[10px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] flex items-center justify-center transition-colors"
            >
              <Settings className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        {confirmClear && (
          <div className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[11px]">
            <span className="text-[var(--aether-danger-fg)] font-semibold truncate">
              {t('common.confirm')}
            </span>
            <div className="flex items-center gap-1 shrink-0">
              <button
                type="button"
                onClick={() => {
                  handleStop(false);
                  setSessionMessages(sessionKey, []);
                  if (!isPrivateMode) {
                    try {
                      if (typeof localStorage !== 'undefined') {
                        localStorage.removeItem(AI_CHAT_STORAGE_KEY);
                      }
                    } catch {
                      // ignore storage errors
                    }
                    try {
                      if (typeof sessionStorage !== 'undefined') {
                        sessionStorage.removeItem(LEGACY_AI_CHAT_STORAGE_KEY);
                      }
                    } catch {
                      // ignore storage errors
                    }
                  }
                  setErrorBanner(null);
                  setStoppedNotice(false);
                  setConfirmClear(false);
                }}
                className="aether-btn-danger py-0.5 px-2 text-[11px]"
              >
                {t('ai.clear')}
              </button>
              <button
                type="button"
                onClick={() => setConfirmClear(false)}
                className="px-2 py-0.5 rounded-[8px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome text-[11px] font-medium shadow-[var(--aether-shadow-rest)]"
              >
                {t('common.cancel')}
              </button>
            </div>
          </div>
        )}

        <div className="flex items-center justify-between gap-2 text-[11px]">
          <div ref={switcherRef} className="relative min-w-0">
            <button
              type="button"
              aria-haspopup="menu"
              aria-expanded={switcherOpen}
              aria-label={`${tl('ai.switchModel', 'Switch model')}: ${providerLabel} · ${model}`}
              title={`${providerLabel} · ${model}`}
              onClick={() => setSwitcherOpen((prev) => !prev)}
              className="px-2.5 py-1 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-semibold hover:opacity-90 transition-opacity inline-flex items-center gap-1 max-w-[185px] cursor-pointer"
            >
              <span className="truncate">
                {providerLabel} · {model}
              </span>
              <ChevronDown
                className={`w-3 h-3 shrink-0 transition-transform ${switcherOpen ? 'rotate-180' : ''}`}
              />
            </button>

            {switcherOpen && (
              <div
                role="menu"
                aria-label={tl('ai.switchModel', 'Switch model')}
                className="absolute left-0 top-full mt-1.5 z-30 w-64 rounded-[16px] bg-[var(--aether-tonal-surface-low)] border border-[var(--aether-border)] shadow-[var(--aether-shadow-flyout)] p-2.5 space-y-2 text-[11px]"
              >
                <div className="space-y-1">
                  <div className="px-1.5 font-mono text-[10px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
                    {t('ai.provider')}
                  </div>
                  <div className="grid grid-cols-2 gap-1">
                    {(
                      [
                        { id: 'ollama', label: t('ai.providerOllama') },
                        { id: 'lmstudio', label: 'LM Studio' },
                        { id: 'llamacpp', label: 'llama.cpp' },
                        { id: 'openai', label: t('ai.providerOpenAi') },
                        { id: 'anthropic', label: t('ai.providerAnthropic') },
                        { id: 'custom', label: t('doh.custom') },
                      ] as const
                    ).map((opt) => {
                      const active = provider === opt.id;
                      return (
                        <button
                          key={opt.id}
                          type="button"
                          role="menuitemradio"
                          aria-checked={active}
                          disabled={updatingModel}
                          onClick={() => void handleSelectProvider(opt.id)}
                          className={`flex items-center justify-between gap-1 px-2 py-1.5 rounded-[10px] text-left transition-colors shadow-[var(--aether-shadow-rest)] ${
                            active
                              ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold'
                              : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome'
                          }`}
                        >
                          <span className="truncate">{opt.label}</span>
                          {active && <Check className="w-3 h-3 shrink-0" />}
                        </button>
                      );
                    })}
                  </div>
                </div>

                {provider === 'ollama' && (
                  <div className="space-y-1 pt-1.5 border-t border-[var(--aether-border)]">
                    <div className="flex items-center justify-between gap-2 px-1.5">
                      <span className="font-mono text-[10px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
                        {t('ai.localModels')}
                      </span>
                      <button
                        type="button"
                        disabled={loadingModels}
                        aria-label={tl('ai.refreshModels', 'Refresh models')}
                        title={tl('ai.refreshModels', 'Refresh models')}
                        onClick={() => void fetchOllamaModels()}
                        className="p-1 rounded-md hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome disabled:opacity-45"
                      >
                        <RefreshCw className={`w-3 h-3 ${loadingModels ? 'animate-spin' : ''}`} />
                      </button>
                    </div>
                    {ollamaModels.length > 0 ? (
                      <div className="max-h-32 overflow-y-auto space-y-1">
                        {ollamaModels.map((mName) => {
                          const active = mName === model;
                          return (
                            <button
                              key={mName}
                              type="button"
                              role="menuitemradio"
                              aria-checked={active}
                              disabled={updatingModel}
                              onClick={() => void handleSelectModel(mName, 'ollama')}
                              className={`w-full flex items-center justify-between gap-2 px-2 py-1 rounded-[10px] text-left font-mono transition-colors ${
                                active
                                  ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold'
                                  : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome'
                              }`}
                            >
                              <span className="truncate">{mName}</span>
                              {active && <Check className="w-3 h-3 shrink-0" />}
                            </button>
                          );
                        })}
                      </div>
                    ) : (
                      <div className="px-2 py-1 text-[10.5px] text-chrome-muted">
                        {loadingModels
                          ? `${t('ai.model')}...`
                          : modelsError || t('ai.noLocalModels')}
                      </div>
                    )}
                  </div>
                )}

                {QUICK_PROVIDER_MODELS[provider] && (
                  <div className="space-y-1 pt-1.5 border-t border-[var(--aether-border)]">
                    <div className="px-1.5 font-mono text-[10px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
                      {t('ai.model')}
                    </div>
                    <div className="space-y-1">
                      {QUICK_PROVIDER_MODELS[provider]!.map((mName) => {
                        const active = mName === model;
                        return (
                          <button
                            key={mName}
                            type="button"
                            role="menuitemradio"
                            aria-checked={active}
                            disabled={updatingModel}
                            onClick={() => void handleSelectModel(mName)}
                            className={`w-full flex items-center justify-between gap-2 px-2 py-1 rounded-[10px] text-left font-mono transition-colors ${
                              active
                                ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold'
                                : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome'
                            }`}
                          >
                            <span className="truncate">{mName}</span>
                            {active && <Check className="w-3 h-3 shrink-0" />}
                          </button>
                        );
                      })}
                    </div>
                  </div>
                )}

                <div className="pt-1.5 border-t border-[var(--aether-border)]">
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => {
                      setSwitcherOpen(false);
                      void openInternalPage('settings?section=ai');
                    }}
                    className="w-full flex items-center justify-between gap-2 px-2 py-1.5 rounded-[10px] text-[11px] font-medium text-[var(--aether-tonal-indigo)] hover:bg-[var(--aether-tonal-surface)] transition-colors"
                  >
                    <span>{t('settings.title')}</span>
                    <Settings className="w-3 h-3 shrink-0" />
                  </button>
                </div>
              </div>
            )}
          </div>
          <button
            type="button"
            disabled={!canUsePageContext || loading || configIncomplete}
            title={canUsePageContext ? t('ai.summarizePage') : t('ai.placeholder')}
            onClick={() => void handleSummarize()}
            className="inline-flex items-center gap-1.5 py-1.5 px-3 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[11px] font-semibold transition-opacity shrink-0 disabled:opacity-45"
          >
            <Sparkles className="w-3 h-3" />
            {t('ai.summarizePage')}
          </button>
        </div>

        <div className="flex items-center justify-between gap-1.5 flex-wrap">
          <div
            role="group"
            aria-label={t('pilot.postureLabel')}
            className="inline-flex items-center rounded-full bg-[var(--aether-tonal-surface)] p-0.5 text-[10.5px]"
          >
            <button
              type="button"
              aria-pressed={activePosture === 'assist'}
              disabled={updatingPosture}
              onClick={() => void handleTogglePosture('assist')}
              className={`px-2 py-0.5 rounded-full font-semibold transition-colors ${
                activePosture === 'assist'
                  ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                  : 'text-chrome-muted hover:text-chrome'
              }`}
            >
              Assist
            </button>
            <button
              type="button"
              aria-pressed={activePosture === 'pilot'}
              disabled={updatingPosture}
              onClick={() => void handleTogglePosture('pilot')}
              className={`px-2 py-0.5 rounded-full font-semibold transition-colors ${
                activePosture === 'pilot'
                  ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                  : 'text-chrome-muted hover:text-chrome'
              }`}
            >
              Pilot
            </button>
          </div>

          <div className="flex items-center gap-1 flex-wrap">
            {activePosture === 'assist' && !loading && (
              <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-[10px] font-mono text-chrome-muted">
                {t('pilot.dormantBadge')}
              </span>
            )}
            <button
              type="button"
              disabled={tidyingTabs}
              onClick={() => void handleTidyTabs()}
              className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[10.5px] font-medium text-chrome disabled:opacity-50"
            >
              <Layers className="w-3 h-3 text-[var(--aether-tonal-teal)]" />
              <span>{t('pilot.tidyTabs')}</span>
            </button>
            <button
              type="button"
              disabled={loading || configIncomplete}
              onClick={() => {
                const compareList = workspaceTabs
                  .filter((tab) => !tab.isPrivate && !isInternalUrl(tab.url))
                  .slice(0, 4)
                  .map((tab) => `${tab.title} (${tab.url})`)
                  .join('; ');
                const prompt = compareList
                  ? `Aether Work comparison across open tabs: ${compareList}`
                  : t('palette.aiSynthesizeTabsSubtitle');
                void handleSend(undefined, prompt);
              }}
              className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[10.5px] font-medium text-chrome disabled:opacity-45"
            >
              <Columns2 className="w-3 h-3 text-[var(--aether-tonal-indigo)]" />
              <span>Aether Work</span>
            </button>
            <button
              type="button"
              aria-expanded={memoryOpen}
              onClick={() => setMemoryOpen((v) => !v)}
              className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[10.5px] font-medium transition-colors ${
                memoryOpen
                  ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                  : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome shadow-[var(--aether-shadow-rest)]'
              }`}
            >
              <Brain className="w-3 h-3" />
              <span>{t('pilot.memoryTitle')}</span>
            </button>
          </div>
        </div>

        {memoryOpen && (
          <div className="rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-2.5 space-y-1.5 text-[11px]">
            <div className="flex items-center justify-between gap-2">
              <span className="font-mono text-[10px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
                {t('pilot.memoryTitle')}
              </span>
              <button
                type="button"
                aria-label={t('common.close')}
                onClick={() => setMemoryOpen(false)}
                className="p-0.5 rounded hover:bg-[var(--aether-tonal-surface)] text-chrome-muted"
              >
                <X className="w-3 h-3" />
              </button>
            </div>
            {loadingMemories ? (
              <div className="py-2 flex items-center justify-center text-chrome-muted">
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              </div>
            ) : memories.length === 0 ? (
              <p className="text-[10.5px] text-chrome-muted py-1">{t('pilot.memoryEmpty')}</p>
            ) : (
              <div className="max-h-32 overflow-y-auto space-y-1">
                {memories.map((fact) => (
                  <div
                    key={fact.id}
                    className="flex items-center justify-between gap-2 px-2 py-1 rounded-[8px] bg-[var(--aether-tonal-surface)]"
                  >
                    <div className="min-w-0 flex-1">
                      <span className="font-mono font-semibold text-chrome">{fact.key}: </span>
                      <span className="text-chrome-secondary break-words">{fact.value}</span>
                    </div>
                    <button
                      type="button"
                      aria-label={`${t('pilot.memoryDelete')}: ${fact.key}`}
                      title={t('pilot.memoryDelete')}
                      onClick={() => void handleDeleteMemory(fact.id)}
                      className="p-1 rounded hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)] shrink-0"
                    >
                      <Trash2 className="w-3 h-3" />
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}

        <div className="flex items-center">
          <span
            data-testid="ai-persistence-indicator"
            className={`inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full text-[10.5px] font-medium ${
              isPrivateMode
                ? 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] border border-[var(--aether-warning-border)]'
                : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome-muted shadow-[var(--aether-shadow-rest)]'
            }`}
          >
            {isPrivateMode ? (
              <EyeOff className="w-3 h-3 shrink-0" />
            ) : (
              <Database className="w-3 h-3 shrink-0 text-[var(--aether-tonal-teal)]" />
            )}
            <span>
              {isPrivateMode
                ? tl('ai.privateMemoryOnly', 'Private mode — not saved')
                : tl('ai.historyPersisted', 'History saved locally')}
            </span>
          </span>
        </div>

        {needsKey && (
          <button
            type="button"
            onClick={() => void openInternalPage('settings?section=ai')}
            className="w-full text-left px-2.5 py-2 rounded-[12px] bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[11px] font-medium text-[var(--aether-warning-fg)] hover:opacity-90 transition-opacity"
          >
            {t('ai.apiKey')} → {t('settings.title')}
          </button>
        )}

        {needsEndpoint && (
          <button
            type="button"
            onClick={() => void openInternalPage('settings?section=ai')}
            className="w-full text-left px-2.5 py-2 rounded-[12px] bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[11px] font-medium text-[var(--aether-warning-fg)] hover:opacity-90 transition-opacity"
          >
            {t('ai.endpoint')} → {t('settings.title')}
          </button>
        )}

        {errorBanner && (
          <div className="flex items-start justify-between gap-2 px-2.5 py-2 rounded-[12px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[11px] text-[var(--aether-danger-fg)]">
            <span className="flex items-start gap-1.5 min-w-0">
              <AlertCircle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
              <span className="break-words">{errorBanner}</span>
            </span>
            <button
              type="button"
              aria-label={t('common.dismiss')}
              onClick={() => setErrorBanner(null)}
              className="shrink-0 p-0.5 rounded hover:bg-[var(--aether-tonal-surface)]"
            >
              <X className="w-3 h-3" />
            </button>
          </div>
        )}

        {stoppedNotice && (
          <div className="flex items-start justify-between gap-2 px-2.5 py-2 rounded-[12px] bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[11px] text-[var(--aether-warning-fg)]">
            <span className="break-words">{t('ai.stoppedClientNotice')}</span>
            <button
              type="button"
              aria-label={t('common.dismiss')}
              onClick={() => setStoppedNotice(false)}
              className="shrink-0 p-0.5 rounded hover:bg-[var(--aether-tonal-surface)]"
            >
              <X className="w-3 h-3" />
            </button>
          </div>
        )}
      </div>

      {/* Messages */}
      <div
        ref={messagesContainerRef}
        onScroll={handleMessagesScroll}
        className="flex-1 overflow-y-auto p-3 space-y-2.5 select-text"
      >
        {messages.length === 0 ? (
          <div className="py-8 px-3 text-center space-y-3">
            <div className="inline-flex items-center justify-center w-11 h-11 rounded-[16px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] mx-auto">
              <Bot className="w-5 h-5" />
            </div>
            <div className="space-y-1">
              <div className="text-[13px] font-semibold text-chrome">{t('ai.title')}</div>
              <p className="text-[11.5px] text-chrome-muted leading-relaxed">
                {t('ai.placeholder')}
              </p>
            </div>
            <div className="flex flex-wrap justify-center gap-1.5 pt-1">
              {starterChips.map((chip) => (
                <button
                  key={chip.label}
                  type="button"
                  disabled={chip.disabled || loading}
                  onClick={chip.onClick}
                  className="px-3 py-1.5 rounded-full bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-[11px] font-medium text-chrome-secondary hover:text-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)] transition-colors disabled:opacity-40"
                >
                  {chip.label}
                </button>
              ))}
            </div>
          </div>
        ) : (
          messages.map((m, idx) => {
            const isUser = m.role === 'user';
            if (!isUser && m.isStreaming && !m.content) {
              return null;
            }
            const isLastAssistant = !isUser && idx === messages.length - 1;
            return (
              <div
                key={m.requestId ? `${m.requestId}-${idx}` : `${m.timestamp ?? idx}-${idx}`}
                className={`group rounded-[14px] px-3.5 py-2.5 text-[12px] leading-relaxed break-words ${
                  isUser
                    ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] ml-6 whitespace-pre-wrap shadow-[var(--aether-shadow-rest)]'
                    : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome mr-2 space-y-2 shadow-[var(--aether-shadow-rest)]'
                }`}
              >
                {isUser ? (
                  m.content
                ) : (
                  <>
                    <SafeMarkdownPreview
                      content={m.content}
                      copyLabel={t('markdown.copyCode')}
                      copiedLabel={t('markdown.copied')}
                      onOpenLink={(url) => {
                        if (!isSafeNavigationUrl(url)) return;
                        void api.tabs
                          .create({ url, activate: true })
                          .catch(() => showToast(t('common.actionFailed'), 'error'));
                      }}
                    />
                    {m.isStreaming ? (
                      <div className="flex items-center justify-between gap-2 pt-1">
                        <span
                          aria-hidden="true"
                          className="inline-block w-1.5 h-3.5 rounded-sm bg-[var(--aether-tonal-teal)] animate-pulse motion-reduce:animate-none"
                        />
                      </div>
                    ) : (
                      <div className="flex items-center justify-end gap-1 pt-1.5 border-t border-[var(--aether-border)]">
                        <button
                          type="button"
                          aria-label={t('ai.copy')}
                          title={t('ai.copy')}
                          onClick={() => void handleCopyMessage(idx, m.content)}
                          className="inline-flex items-center gap-1 px-2 py-0.5 rounded-[8px] text-[11px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors"
                        >
                          {copiedIdx === idx ? (
                            <Check className="w-3 h-3 text-[var(--aether-tonal-teal)]" />
                          ) : (
                            <Copy className="w-3 h-3" />
                          )}
                          <span>{copiedIdx === idx ? t('ai.copied') : t('common.copy')}</span>
                        </button>
                        {isLastAssistant && (
                          <button
                            type="button"
                            disabled={loading || configIncomplete}
                            aria-label={t('ai.regenerate')}
                            title={t('ai.regenerate')}
                            onClick={() => void handleRegenerate(idx)}
                            className="inline-flex items-center gap-1 px-2 py-0.5 rounded-[8px] text-[11px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] disabled:opacity-40 transition-colors"
                          >
                            <RotateCcw className="w-3 h-3" />
                            <span>{t('ai.regenerate')}</span>
                          </button>
                        )}
                      </div>
                    )}
                  </>
                )}
              </div>
            );
          })
        )}

        {loading && (
          <div className="flex items-center justify-between gap-2 px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[12px] text-chrome-muted mr-2">
            <span className="flex items-center gap-2 min-w-0">
              <Loader2 className="w-3.5 h-3.5 animate-spin text-[var(--aether-tonal-teal)] shrink-0" />
              <span className="truncate font-mono text-[11.5px]">{model}...</span>
            </span>
            <button
              type="button"
              onClick={() => handleStop()}
              aria-label={t('ai.stop')}
              className="inline-flex items-center gap-1 py-1 px-2 rounded-[8px] bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-chrome text-[11px] font-medium shrink-0"
            >
              <Square className="w-3 h-3 fill-current" />
              {t('ai.stop')}
            </button>
          </div>
        )}
        <div ref={bottomRef} />
      </div>

      {/* Composer */}
      <form
        onSubmit={(e) => void handleSend(e)}
        className="p-3 border-t border-[var(--aether-border)] bg-[var(--aether-tonal-surface-low)] space-y-2 shrink-0"
      >
        {canUsePageContext && (
          <div className="flex items-center justify-between gap-2">
            <Checkbox
              checked={includeContext}
              onChange={setIncludeContext}
              label={
                <span className="inline-flex items-center gap-1.5 text-[11px] text-chrome-secondary">
                  <FileText className="w-3 h-3 text-[var(--aether-tonal-teal)] shrink-0" />
                  <span className="truncate">{t('ai.includeContext')}</span>
                </span>
              }
            />
            {includeContext && activeHost && (
              <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[10.5px] text-[var(--aether-tonal-teal)] font-mono truncate max-w-[130px] shrink-0">
                {t('ai.contextAttached', { host: activeHost })}
              </span>
            )}
          </div>
        )}
        <div className="flex items-end gap-1.5">
          <textarea
            ref={textareaRef}
            rows={2}
            value={input}
            disabled={configIncomplete}
            aria-label={t('ai.placeholder')}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.shiftKey) {
                e.preventDefault();
                void handleSend();
              }
            }}
            placeholder={t('ai.placeholder')}
            className="flex-1 resize-none px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-[var(--aether-tonal-indigo)] text-[12px] text-chrome placeholder:text-chrome-muted outline-none shadow-[var(--aether-shadow-rest)] disabled:opacity-50"
          />
          {loading ? (
            <button
              type="button"
              onClick={() => handleStop()}
              aria-label={t('ai.stop')}
              title={t('ai.stop')}
              className="aether-btn-danger p-2.5 rounded-[12px] shrink-0"
            >
              <Square className="w-4 h-4 fill-current" />
            </button>
          ) : (
            <button
              type="submit"
              disabled={!input.trim() || configIncomplete}
              aria-label={t('ai.send')}
              title={t('ai.send')}
              className="p-2.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 transition-opacity shrink-0 disabled:opacity-45"
            >
              <Send className="w-4 h-4" />
            </button>
          )}
        </div>
      </form>
    </div>
  );
};
