import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Database, EyeOff } from 'lucide-react';
import type { AiImageAttachment, AiPosture, PilotRunState } from '@shared/types';
import {
  isCapabilityEnabled,
  useApi,
  useCapabilities,
  useSettingsCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { createTl, useI18n } from '../../i18n';
import { getHostname, isInternalUrl, isSafeNavigationUrl } from '../../utils/format';
import { isSafeHttpUrl } from '../../utils/navigation';
import {
  clearPrivatePendingAiPrompt,
  consumePrivatePendingAiPrompt,
  setPrivatePendingAiPrompt,
} from '../../utils/pendingAiPrompt';
import {
  AI_CHAT_STORAGE_KEY,
  AI_MAX_CONTEXT_TABS,
  AI_PENDING_CONTEXT_TABS_KEY,
  AI_PENDING_PROMPT_KEY,
  AI_SUBMIT_PROMPT_EVENT,
  LEGACY_AI_CHAT_STORAGE_KEY,
  buildRewriteInstruction,
  sanitizeContextTabIds,
  type AiRewriteMode,
  type AiSubmitPromptDetail,
  type PanelChatMessage,
} from './ai/aiChatUtils';
import { AiComposer } from './ai/AiComposer';
import { AiMemoryDrawer } from './ai/AiMemoryDrawer';
import { AiPanelAlerts } from './ai/AiPanelAlerts';
import { AiPanelIdentityRow } from './ai/AiPanelIdentityRow';
import { AiPanelMessagesArea } from './ai/AiPanelMessagesArea';
import { AiRewriteBar } from './ai/AiRewriteBar';
import { AiRagCitationsDrawer } from './ai/AiRagCitationsDrawer';
import { AiSkillsDrawer } from './ai/AiSkillsDrawer';
import { useAiVisionAttachments } from './ai/AiVisionAttachments';
import { PilotRunTimeline, isPilotRunActive } from './ai/PilotRunTimeline';
import { AiPanelToolStrip } from './ai/AiPanelToolStrip';
import { useAiControls } from './ai/useAiControls';
import { useAiStreams } from './ai/useAiStreams';

export { setPrivatePendingAiPrompt };

export const AiAssistantPanel: React.FC = () => {
  const { settings } = useSettingsCore();
  const capabilities = useCapabilities();
  if (settings.aiPosture === 'pure' || !isCapabilityEnabled(capabilities, 'aiAssist')) {
    return null;
  }
  return <AiAssistantPanelInner />;
};

const AiAssistantPanelInner: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const capabilities = useCapabilities();
  const { showToast } = useToast();
  const { tabs, workspaces, activeTab, activeTabId, activeWorkspace, workspaceTabs, openInternalPage } =
    useTabsCore();
  const { t, lang } = useI18n();
  const tl = useMemo(() => createTl(t), [t]);

  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const privateSessionKey = activeWorkspace?.isPrivate
    ? `private:ws:${activeWorkspace.id}`
    : `private:tab:${activeTabId ?? 'default'}`;
  const sessionKey = isPrivateMode ? privateSessionKey : 'normal';
  const isPrivateModeRef = useRef(isPrivateMode);
  isPrivateModeRef.current = isPrivateMode;
  const activeTabIdRef = useRef(activeTabId);
  activeTabIdRef.current = activeTabId;

  const isWebPage = Boolean(activeTab && !isInternalUrl(activeTab.url));
  const canUsePageContext = isWebPage && !isPrivateMode;
  const activeHost = canUsePageContext && activeTab ? getHostname(activeTab.url) : '';
  const provider = settings.aiProvider || 'ollama';
  const model = settings.aiModel || 'llama3.2';
  const isLocalProvider = provider === 'ollama' || provider === 'lmstudio' || provider === 'llamacpp';
  const needsKey = !isLocalProvider && provider !== 'custom' && !settings.aiApiKeyConfigured;
  const needsEndpoint = provider === 'custom' && !isSafeHttpUrl(settings.aiEndpoint);
  const configIncomplete = needsKey || needsEndpoint;
  const activePosture: Exclude<AiPosture, 'pure'> =
    settings.aiPosture === 'assist'
      ? 'assist'
      : settings.aiPosture === 'pilot' || capabilities.aiPosture === 'pilot'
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

  const [input, setInput] = useState('');
  const [includeContext, setIncludeContext] = useState(true);
  const [includeMemory, setIncludeMemory] = useState(true);
  const [selectedContextTabIds, setSelectedContextTabIds] = useState<string[]>([]);
  const [confirmClear, setConfirmClear] = useState(false);
  const [skillsOpen, setSkillsOpen] = useState(false);
  const [ragOpen, setRagOpen] = useState(false);
  const [skillPilotRun, setSkillPilotRun] = useState<PilotRunState | null>(null);
  const [copiedIdx, setCopiedIdx] = useState<number | null>(null);
  const [rewriteState, setRewriteState] = useState<{
    text: string;
    tabId?: string;
    mode: AiRewriteMode;
    result: string;
    loading: boolean;
    error: string | null;
    copied: boolean;
  } | null>(null);

  const eligibleContextTabs = useMemo(
    () =>
      isPrivateMode
        ? []
        : workspaceTabs.filter((tab) => !tab.isPrivate && !isInternalUrl(tab.url)),
    [isPrivateMode, workspaceTabs]
  );
  const eligibleContextTabsRef = useRef(eligibleContextTabs);
  eligibleContextTabsRef.current = eligibleContextTabs;
  const effectiveIncludeMemory = isPrivateMode ? false : includeMemory;
  const rewriteReqSeqRef = useRef(0);
  const rewriteCopyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    if (isPrivateMode) {
      setSelectedContextTabIds((prev) => (prev.length === 0 ? prev : []));
      return;
    }
    setSelectedContextTabIds((prev) => {
      if (prev.length === 0) return prev;
      const next = sanitizeContextTabIds(prev, eligibleContextTabs, AI_MAX_CONTEXT_TABS);
      return next.length === prev.length && next.every((id, i) => id === prev[i]) ? prev : next;
    });
  }, [isPrivateMode, eligibleContextTabs]);

  const vision = useAiVisionAttachments({ api, activeTabId, sessionKey, showToast, tl });
  const controls = useAiControls({
    api, settings, activeWorkspace, activePosture, provider, showToast, t,
  });

  const {
    messages,
    loading,
    errorBanner,
    setErrorBanner,
    stoppedNotice,
    setStoppedNotice,
    autoScrollPausedRef,
    setSessionMessages,
    runChatRequest,
    runSummarizeRequest,
    handleStop,
  } = useAiStreams({
    api,
    tabs,
    workspaces,
    activeTabId,
    isPrivateMode,
    isWebPage,
    includeContext,
    includeMemory: effectiveIncludeMemory,
    selectedContextTabIds,
    sessionKey,
    privateSessionKey,
    showToast,
    t,
  });

  const bottomRef = useRef<HTMLDivElement>(null);
  const messagesContainerRef = useRef<HTMLDivElement>(null);
  const scrollRafRef = useRef<number | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const copyTimerRef = useRef<number | null>(null);
  const messagesRef = useRef(messages);
  messagesRef.current = messages;
  const sessionKeyRef = useRef(sessionKey);
  sessionKeyRef.current = sessionKey;
  const isPrivateRef = useRef(isPrivateMode);
  isPrivateRef.current = isPrivateMode;
  const loadingRef = useRef(loading);
  loadingRef.current = loading;
  const langRef = useRef(lang);
  langRef.current = lang;
  const configIncompleteRef = useRef(configIncomplete);
  configIncompleteRef.current = configIncomplete;
  const completedPilotRunIdsRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    if ((activePosture !== 'pilot' || isPrivateMode) && controls.pilotAgentMode) {
      controls.setPilotAgentMode(false);
    }
  }, [activePosture, isPrivateMode, controls.pilotAgentMode, controls.setPilotAgentMode]);

  useEffect(() => {
    if (controls.pilotRun) setSkillPilotRun(null);
  }, [controls.pilotRun]);

  useEffect(() => {
    const run = controls.pilotRun;
    if (!run || run.status !== 'completed') return;
    const answer = run.finalAnswer?.trim();
    if (!answer) return;
    if (completedPilotRunIdsRef.current.has(run.runId)) return;
    completedPilotRunIdsRef.current.add(run.runId);
    setSessionMessages('normal', (prev) => [
      ...prev,
      {
        role: 'assistant',
        content: answer,
        timestamp: Date.now(),
        requestId: `pilot:${run.runId}`,
      },
    ]);
  }, [controls.pilotRun, setSessionMessages]);

  useEffect(() => {
    setConfirmClear(false);
    setCopiedIdx(null);
    rewriteReqSeqRef.current += 1;
    setRewriteState(null);
    controls.setSwitcherOpen(false);
    if (isPrivateMode) {
      const pending = consumePrivatePendingAiPrompt(activeTabId);
      if (pending) setInput(pending);
    }
  }, [sessionKey, isPrivateMode, activeTabId, controls.setSwitcherOpen]);

  const handleMessagesScroll = useCallback(() => {
    const el = messagesContainerRef.current;
    if (!el) return;
    autoScrollPausedRef.current = el.scrollHeight - el.scrollTop - el.clientHeight > 40;
  }, [autoScrollPausedRef]);

  useEffect(() => {
    if (autoScrollPausedRef.current) return;
    if (scrollRafRef.current !== null) window.cancelAnimationFrame(scrollRafRef.current);
    scrollRafRef.current = window.requestAnimationFrame(() => {
      scrollRafRef.current = null;
      if (!autoScrollPausedRef.current && typeof bottomRef.current?.scrollIntoView === 'function') {
        bottomRef.current.scrollIntoView({ behavior: loading ? 'auto' : 'smooth' });
      }
    });
    return () => {
      if (scrollRafRef.current !== null) {
        window.cancelAnimationFrame(scrollRafRef.current);
        scrollRafRef.current = null;
      }
    };
  }, [messages, loading, autoScrollPausedRef]);

  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${Math.min(120, Math.max(44, el.scrollHeight))}px`;
  }, [input]);

  const handleSend = useCallback(
    async (
      e?: React.FormEvent,
      overrideText?: string,
      opts?: {
        includeContext?: boolean;
        contextTabIds?: readonly string[];
        includeMemory?: boolean;
        attachments?: AiImageAttachment[];
      }
    ) => {
      e?.preventDefault();
      const pendingAttachments =
        opts?.attachments ?? (overrideText === undefined ? vision.attachments : []);
      const rawText = (overrideText ?? input).trim();
      const text =
        rawText ||
        (pendingAttachments.length > 0
          ? tl('ai.visionDefaultPrompt', 'Analyze the attached image(s).')
          : '');
      if (!text || loadingRef.current || configIncompleteRef.current) return;
      const targetSessionKey = sessionKeyRef.current;
      const targetPrivate = isPrivateRef.current;
      const launchPilotAgent =
        pendingAttachments.length === 0 &&
        activePosture === 'pilot' &&
        !targetPrivate &&
        controls.pilotAgentMode;
      if (launchPilotAgent && controls.startingPilotRun) return;
      const nextHistory: PanelChatMessage[] = [
        ...messagesRef.current,
        {
          role: 'user' as const,
          content: text,
          timestamp: Date.now(),
          ...(pendingAttachments.length > 0
            ? { attachmentCount: pendingAttachments.length }
            : {}),
        },
      ];
      setSessionMessages(targetSessionKey, nextHistory);
      if (overrideText === undefined) {
        setInput('');
        if (pendingAttachments.length > 0) vision.clearAttachments();
      }
      setConfirmClear(false);
      if (launchPilotAgent) {
        await controls.startPilotRun(text, activeTabIdRef.current);
        return;
      }
      await runChatRequest(nextHistory, targetSessionKey, targetPrivate, {
        ...opts,
        ...(pendingAttachments.length > 0 ? { attachments: pendingAttachments } : {}),
      });
    },
    [
      input, vision.attachments, vision.clearAttachments, tl, activePosture,
      controls.pilotAgentMode, controls.startingPilotRun, controls.startPilotRun,
      setSessionMessages, runChatRequest,
    ]
  );

  const handleSendRef = useRef(handleSend);
  handleSendRef.current = handleSend;

  useEffect(() => {
    const consumePendingPrompt = (incoming?: string, incomingTabIds?: readonly string[]) => {
      let text = incoming?.trim() ?? '';
      let pendingTabIds: string[] = [];
      if (isPrivateModeRef.current) {
        const stored = consumePrivatePendingAiPrompt(activeTabIdRef.current);
        if (!text) text = stored;
      } else {
        try {
          if (!text) text = sessionStorage.getItem(AI_PENDING_PROMPT_KEY)?.trim() ?? '';
          sessionStorage.removeItem(AI_PENDING_PROMPT_KEY);
          const rawTabs = sessionStorage.getItem(AI_PENDING_CONTEXT_TABS_KEY);
          if (rawTabs) {
            const parsed: unknown = JSON.parse(rawTabs);
            if (Array.isArray(parsed)) {
              pendingTabIds = parsed.filter((id): id is string => typeof id === 'string');
            }
          }
          sessionStorage.removeItem(AI_PENDING_CONTEXT_TABS_KEY);
        } catch {
          // ignore
        }
        if (text) clearPrivatePendingAiPrompt();
      }
      if (!isPrivateModeRef.current) {
        const merged = sanitizeContextTabIds(
          incomingTabIds && incomingTabIds.length > 0 ? incomingTabIds : pendingTabIds,
          eligibleContextTabsRef.current,
          AI_MAX_CONTEXT_TABS
        );
        if (merged.length > 0) setSelectedContextTabIds(merged);
      }
      if (text) {
        setInput(text);
        window.requestAnimationFrame(() => textareaRef.current?.focus());
      }
    };
    consumePendingPrompt();

    const clearPendingHandoff = () => {
      clearPrivatePendingAiPrompt();
      if (!isPrivateModeRef.current) {
        try {
          sessionStorage.removeItem(AI_PENDING_PROMPT_KEY);
          sessionStorage.removeItem(AI_PENDING_CONTEXT_TABS_KEY);
        } catch {
          // ignore
        }
      }
    };

    const onPrefill = (e: Event) => {
      const detail = (e as CustomEvent<string>).detail;
      consumePendingPrompt(typeof detail === 'string' ? detail : undefined);
    };

    const onSubmitPrompt = (e: Event) => {
      const detail = (e as CustomEvent<AiSubmitPromptDetail>).detail;
      if (!detail || typeof detail !== 'object') return;
      if (detail.mode === 'rewrite' && detail.rewriteText?.trim()) {
        clearPendingHandoff();
        setRewriteState({
          text: detail.rewriteText.trim(),
          mode: 'improve',
          result: '',
          loading: false,
          error: null,
          copied: false,
        });
        return;
      }
      const prompt = typeof detail.prompt === 'string' ? detail.prompt.trim() : '';
      if (!prompt) return;
      clearPendingHandoff();
      const validTabIds =
        !isPrivateModeRef.current && Array.isArray(detail.contextTabIds)
          ? sanitizeContextTabIds(
              detail.contextTabIds,
              eligibleContextTabsRef.current,
              AI_MAX_CONTEXT_TABS
            )
          : [];
      if (validTabIds.length > 0) {
        setSelectedContextTabIds(validTabIds);
      }
      if (!loadingRef.current && !configIncompleteRef.current) {
        setInput('');
        void handleSendRef.current(undefined, prompt, {
          ...(typeof detail.includeContext === 'boolean'
            ? { includeContext: isPrivateModeRef.current ? false : detail.includeContext }
            : {}),
          ...(validTabIds.length > 0 ? { contextTabIds: validTabIds } : {}),
        });
      } else {
        setInput(prompt);
        window.requestAnimationFrame(() => textareaRef.current?.focus());
      }
    };

    const unsubInline = api.on?.aiInlineAction?.((payload) => {
      if (!payload || typeof payload.text !== 'string') return;
      const snippet = payload.text.trim();
      if (!snippet) return;
      if (payload.action === 'rewrite') {
        setRewriteState({
          text: snippet,
          tabId: payload.tabId,
          mode: 'improve',
          result: '',
          loading: false,
          error: null,
          copied: false,
        });
        return;
      }
      const askPrompt = `Explain or answer about the following selection:\n\n"${snippet}"`;
      const validTabIds =
        !isPrivateModeRef.current && payload.tabId
          ? sanitizeContextTabIds([payload.tabId], eligibleContextTabsRef.current, AI_MAX_CONTEXT_TABS)
          : [];
      if (validTabIds.length > 0) {
        setSelectedContextTabIds(validTabIds);
      }
      if (!loadingRef.current && !configIncompleteRef.current) {
        setInput('');
        void handleSendRef.current(undefined, askPrompt, {
          includeContext: validTabIds.length > 0,
          ...(validTabIds.length > 0 ? { contextTabIds: validTabIds } : {}),
        });
      } else {
        setInput(askPrompt);
        window.requestAnimationFrame(() => textareaRef.current?.focus());
      }
    });

    window.addEventListener('aether:ai-prefill', onPrefill);
    window.addEventListener(AI_SUBMIT_PROMPT_EVENT, onSubmitPrompt);
    return () => {
      window.removeEventListener('aether:ai-prefill', onPrefill);
      window.removeEventListener(AI_SUBMIT_PROMPT_EVENT, onSubmitPrompt);
      unsubInline?.();
      clearPrivatePendingAiPrompt();
      if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
      if (rewriteCopyTimerRef.current !== null) window.clearTimeout(rewriteCopyTimerRef.current);
    };
  }, [api]);

  const handleSummarize = async () => {
    if (!activeTabId || !canUsePageContext || loading || configIncomplete) return;
    const promptMsg: PanelChatMessage = {
      role: 'user',
      content: `${t('ai.summarizePage')}: ${activeTab?.title || activeTab?.url}`,
      timestamp: Date.now(),
      kind: 'summarize',
      summarizeTabId: activeTabId,
      summarizeLang: lang,
    };
    setSessionMessages(sessionKey, (prev) => [...prev, promptMsg]);
    setConfirmClear(false);
    await runSummarizeRequest(activeTabId, lang, sessionKey);
  };

  const handleRegenerate = useCallback(
    async (assistantIdx: number) => {
      if (loadingRef.current || configIncompleteRef.current) return;
      const curMessages = messagesRef.current;
      const targetSessionKey = sessionKeyRef.current;
      const isTargetPrivate = isPrivateRef.current;
      const assistantMsg = curMessages[assistantIdx];
      let cutIdx = assistantIdx - 1;
      while (cutIdx >= 0 && curMessages[cutIdx]?.role !== 'user') cutIdx--;
      if (cutIdx < 0) return;
      const userTrigger = curMessages[cutIdx];
      const baseHistory = curMessages.slice(0, cutIdx + 1);
      setSessionMessages(targetSessionKey, baseHistory);
      const summarizeTabId =
        assistantMsg?.kind === 'summarize'
          ? (assistantMsg.summarizeTabId ?? activeTabIdRef.current)
          : userTrigger?.kind === 'summarize'
            ? (userTrigger.summarizeTabId ?? activeTabIdRef.current)
            : undefined;
      const summarizeLang = assistantMsg?.summarizeLang ?? userTrigger?.summarizeLang ?? langRef.current;
      if ((assistantMsg?.kind === 'summarize' || userTrigger?.kind === 'summarize') && summarizeTabId && !isTargetPrivate) {
        await runSummarizeRequest(summarizeTabId, summarizeLang, targetSessionKey);
        return;
      }
      await runChatRequest(baseHistory, targetSessionKey, isTargetPrivate);
    },
    [setSessionMessages, runSummarizeRequest, runChatRequest]
  );

  const handleCopyMessage = useCallback(async (idx: number, content: string) => {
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
    } catch { showToast(t('common.actionFailed'), 'error'); }
  }, [showToast, t]);

  const handleOpenLink = useCallback((url: string) => {
    if (!isSafeNavigationUrl(url)) return;
    void api.tabs.create({ url, activate: true }).catch(() => showToast(t('common.actionFailed'), 'error'));
  }, [api, showToast, t]);

  const handleToggleContextTab = useCallback((tabId: string) => {
    if (isPrivateModeRef.current) return;
    setSelectedContextTabIds((prev) => {
      if (prev.includes(tabId)) return prev.filter((id) => id !== tabId);
      if (prev.length >= AI_MAX_CONTEXT_TABS) return prev;
      return sanitizeContextTabIds([...prev, tabId], eligibleContextTabsRef.current, AI_MAX_CONTEXT_TABS);
    });
  }, []);

  const handleRemoveContextTab = useCallback((tabId: string) => {
    setSelectedContextTabIds((prev) => prev.filter((id) => id !== tabId));
  }, []);

  const handleRunRewrite = useCallback(async (mode: AiRewriteMode) => {
    if (!rewriteState || rewriteState.loading || configIncompleteRef.current) return;
    if (typeof api.ai.rewriteSelection !== 'function') {
      const fallbackPrompt = buildRewriteInstruction(rewriteState.text, mode, langRef.current);
      setRewriteState(null);
      await handleSendRef.current(undefined, fallbackPrompt, { includeContext: false, contextTabIds: [] });
      return;
    }
    const seq = ++rewriteReqSeqRef.current;
    setRewriteState((prev) => (prev ? { ...prev, mode, loading: true, error: null, copied: false } : null));
    try {
      const res = await api.ai.rewriteSelection({ text: rewriteState.text, mode, tabId: rewriteState.tabId, lang: langRef.current });
      if (rewriteReqSeqRef.current !== seq) return;
      if (!res?.ok || !res.message?.trim()) {
        setRewriteState((prev) => (prev ? { ...prev, loading: false, error: res?.error || t('ai.requestFailed') } : null));
        return;
      }
      setRewriteState((prev) => (prev ? { ...prev, loading: false, result: res.message ?? '', error: null } : null));
    } catch (err) {
      if (rewriteReqSeqRef.current !== seq) return;
      setRewriteState((prev) => (prev ? { ...prev, loading: false, error: err instanceof Error ? err.message : t('ai.requestFailed') } : null));
    }
  }, [api, rewriteState, t]);

  const handleCopyRewrite = useCallback(async () => {
    if (!rewriteState?.result) return;
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(rewriteState.result);
        setRewriteState((prev) => (prev ? { ...prev, copied: true } : null));
        showToast(t('ai.copied'), 'success');
        if (rewriteCopyTimerRef.current !== null) window.clearTimeout(rewriteCopyTimerRef.current);
        rewriteCopyTimerRef.current = window.setTimeout(() => {
          rewriteCopyTimerRef.current = null;
          setRewriteState((prev) => (prev ? { ...prev, copied: false } : null));
        }, 1500);
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  }, [rewriteState?.result, showToast, t]);

  const handleDismissRewrite = useCallback(() => {
    rewriteReqSeqRef.current += 1;
    setRewriteState(null);
  }, []);

  const handleOpenAiSettings = useCallback(() => {
    controls.setSwitcherOpen(false);
    void openInternalPage('settings?section=ai');
  }, [controls.setSwitcherOpen, openInternalPage]);

  const handleToggleSwitcher = useCallback(() => controls.setSwitcherOpen((prev) => !prev), [controls.setSwitcherOpen]);
  const handleQuoteInPrompt = useCallback((text: string) => {
    setInput((prev) => (prev.trim() ? `${prev.trimEnd()}\n\n${text}` : text));
    window.requestAnimationFrame(() => textareaRef.current?.focus());
  }, []);
  const handleVoiceTranscript = useCallback((text: string) => {
    setInput((prev) => (prev.trim() ? `${prev.trimEnd()} ${text}` : text));
    window.requestAnimationFrame(() => textareaRef.current?.focus());
  }, []);
  const handleCloseMemory = useCallback(() => controls.setMemoryOpen(false), [controls.setMemoryOpen]);
  const handleSaveMemory = useCallback(
    (fact: { id?: string; key: string; value: string; tags?: string[] }) =>
      controls.handleSaveMemory(fact),
    [controls.handleSaveMemory]
  );
  const handleStopClick = useCallback(() => handleStop(), [handleStop]);
  const handleSubmitForm = useCallback((e?: React.FormEvent) => void handleSend(e), [handleSend]);
  const displayedPilotRun = skillPilotRun ?? controls.pilotRun;
  const handleCancelPilotRun = useCallback(() => {
    if (skillPilotRun && (!controls.pilotRun || controls.pilotRun.runId !== skillPilotRun.runId)) {
      void api.pilot?.runCancel?.(skillPilotRun.runId).catch(() => showToast(t('common.actionFailed'), 'error'));
      setSkillPilotRun((prev) =>
        prev && isPilotRunActive(prev.status) ? { ...prev, status: 'cancelled' } : prev
      );
      return;
    }
    void controls.cancelPilotRun();
  }, [api, skillPilotRun, controls.pilotRun, controls.cancelPilotRun, showToast, t]);
  const handleDismissPilotRun = useCallback(() => {
    setSkillPilotRun(null);
    controls.dismissPilotRun();
  }, [controls.dismissPilotRun]);
  const handleSkillExecuted = useCallback(
    (res: { kind?: 'expedition' | 'pilotRun'; run?: PilotRunState }) => {
      if (res.kind === 'expedition') {
        void openInternalPage('aether://work');
        showToast(tl('skills.runStartedExpedition', 'Opened Aether Work for skill expedition.'), 'success');
      } else if (res.kind === 'pilotRun' && res.run) {
        setSkillPilotRun(res.run);
        showToast(tl('skills.runStartedPilot', 'Skill run started.'), 'success');
      }
    },
    [openInternalPage, showToast, tl]
  );

  const rewriteModes: ReadonlyArray<{ id: AiRewriteMode; label: string }> = [
    { id: 'improve', label: tl('ai.rewriteImprove', 'Improve') },
    { id: 'shorter', label: tl('ai.rewriteShorter', 'Shorter') },
    { id: 'formal', label: tl('ai.rewriteFormal', 'Formal') },
    { id: 'casual', label: tl('ai.rewriteCasual', 'Casual') },
    { id: 'fix-grammar', label: tl('ai.rewriteFixGrammar', 'Fix Grammar') },
  ];

  const copyCodeLabel = t('markdown.copyCode');
  const copiedCodeLabel = t('markdown.copied');
  const copyLabel = t('ai.copy');
  const copiedLabel = t('ai.copied');
  const commonCopyLabel = t('common.copy');
  const regenerateLabel = t('ai.regenerate');
  const starterChips = [
    ...(canUsePageContext ? [
      { label: t('ai.summarizePage'), onClick: () => void handleSummarize(), disabled: configIncomplete },
      { label: t('ai.starterBullets'), onClick: () => void handleSend(undefined, t('ai.starterBulletsPrompt', { page: activeTab?.title || activeTab?.url || '' })), disabled: configIncomplete },
    ] : []),
    { label: t('ai.starterExplain'), onClick: () => void handleSend(undefined, canUsePageContext ? t('ai.starterExplainPagePrompt') : t('ai.starterHelpPrompt')), disabled: configIncomplete },
  ];

  return (
    <div className="h-full flex flex-col bg-tonal-surface-low text-chrome">
      <div className="px-3 py-2.5 border-b border-[var(--aether-border)] bg-tonal-surface-lowest/75 space-y-2 shrink-0">
        {/* Row 1: Identity + compact model switcher + actions */}
        <AiPanelIdentityRow
          api={api}
          switcherRef={controls.switcherRef}
          switcherOpen={controls.switcherOpen}
          provider={provider}
          providerLabel={providerLabel}
          model={model}
          updatingModel={controls.updatingModel}
          ollamaModels={controls.ollamaModels}
          loadingModels={controls.loadingModels}
          modelsError={controls.modelsError}
          configIncomplete={configIncomplete}
          canUsePageContext={canUsePageContext}
          loading={loading}
          hasMessages={messages.length > 0}
          confirmClear={confirmClear}
          onToggleOpen={handleToggleSwitcher}
          onRefreshModels={() => void controls.fetchOllamaModels()}
          onSelectProvider={(p) => void controls.handleSelectProvider(p)}
          onSelectModel={(m, p) => void controls.handleSelectModel(m, p)}
          onOpenSettings={handleOpenAiSettings}
          onVoiceTranscript={handleVoiceTranscript}
          onSummarize={() => void handleSummarize()}
          onRequestClear={() => setConfirmClear(true)}
          showToast={showToast}
          t={t}
          tl={tl}
        />

        {/* Row 2: Posture segmented control + flat compact tool strip */}
        <AiPanelToolStrip
          activePosture={activePosture}
          updatingPosture={controls.updatingPosture}
          tidyingTabs={controls.tidyingTabs}
          loading={loading}
          configIncomplete={configIncomplete}
          ragOpen={ragOpen}
          skillsOpen={skillsOpen}
          memoryOpen={controls.memoryOpen}
          onTogglePosture={(posture) => void controls.handleTogglePosture(posture)}
          onTidyTabs={() => void controls.handleTidyTabs()}
          onCompareWork={() => {
            const workTabs = eligibleContextTabs.slice(0, AI_MAX_CONTEXT_TABS);
            const workIds = workTabs.map((tab) => tab.id);
            if (workIds.length > 0) setSelectedContextTabIds(workIds);
            const labels = workTabs
              .map((tab) => tab.title?.trim() || getHostname(tab.url))
              .filter(Boolean)
              .join(', ');
            void handleSend(
              undefined,
              labels
                ? t('ai.workComparisonPrompt', { tabs: labels })
                : t('palette.aiSynthesizeTabsSubtitle'),
              {
                includeContext: workIds.length > 0,
                ...(workIds.length > 0 ? { contextTabIds: workIds } : {}),
              }
            );
          }}
          onOpenWorkCanvas={() => void openInternalPage('aether://work')}
          onToggleRag={() => {
            setRagOpen((v) => !v);
            setSkillsOpen(false);
            controls.setMemoryOpen(false);
          }}
          onToggleSkills={() => {
            setSkillsOpen((v) => !v);
            setRagOpen(false);
            controls.setMemoryOpen(false);
          }}
          onToggleMemory={() => {
            controls.setMemoryOpen((v) => !v);
            setSkillsOpen(false);
            setRagOpen(false);
          }}
          t={t}
          tl={tl}
        />

        <AiPanelAlerts
          confirmClear={confirmClear}
          needsKey={needsKey}
          needsEndpoint={needsEndpoint}
          errorBanner={errorBanner}
          stoppedNotice={stoppedNotice}
          onConfirmClear={() => {
            handleStop(false);
            setSessionMessages(sessionKey, []);
            if (!isPrivateMode) {
              try {
                if (typeof localStorage !== 'undefined') localStorage.removeItem(AI_CHAT_STORAGE_KEY);
                if (typeof sessionStorage !== 'undefined') sessionStorage.removeItem(LEGACY_AI_CHAT_STORAGE_KEY);
              } catch {
                // ignore storage errors
              }
            }
            setErrorBanner(null);
            setStoppedNotice(false);
            setConfirmClear(false);
          }}
          onCancelClear={() => setConfirmClear(false)}
          onOpenAiSettings={() => void openInternalPage('settings?section=ai')}
          onDismissError={() => setErrorBanner(null)}
          onDismissStopped={() => setStoppedNotice(false)}
          t={t}
        />

        {ragOpen && (
          <AiRagCitationsDrawer
            api={api} isPrivateMode={isPrivateMode} onClose={() => setRagOpen(false)}
            onQuoteInPrompt={handleQuoteInPrompt} onOpenLink={handleOpenLink}
            showToast={showToast} tl={tl}
          />
        )}

        {skillsOpen && (
          <AiSkillsDrawer
            api={api} activePosture={activePosture} activeTabId={activeTabId}
            activeTabTitle={activeTab?.title} onClose={() => setSkillsOpen(false)}
            onSkillExecuted={handleSkillExecuted} showToast={showToast} tl={tl}
          />
        )}

        {controls.memoryOpen && (
          <AiMemoryDrawer
            memories={controls.memories} loadingMemories={controls.loadingMemories}
            savingMemory={controls.savingMemory} includeMemory={effectiveIncludeMemory}
            isPrivateMode={isPrivateMode} onChangeIncludeMemory={setIncludeMemory}
            onClose={handleCloseMemory} onSaveMemory={handleSaveMemory}
            onDeleteMemory={(id) => void controls.handleDeleteMemory(id)} t={t} tl={tl}
          />
        )}
        {rewriteState && (
          <AiRewriteBar
            state={rewriteState} modes={rewriteModes} configIncomplete={configIncomplete}
            titleLabel={tl('ai.rewriteTitle', 'Rewrite Selection')} dismissLabel={t('common.dismiss')}
            rewritingLabel={tl('ai.rewriting', 'Rewriting...')} copiedLabel={copiedLabel}
            copyLabel={commonCopyLabel} onDismiss={handleDismissRewrite}
            onRunMode={(mode) => void handleRunRewrite(mode)} onCopy={() => void handleCopyRewrite()}
          />
        )}
      </div>

      <AiPanelMessagesArea
        messagesContainerRef={messagesContainerRef}
        bottomRef={bottomRef}
        messages={messages}
        starterChips={starterChips}
        loading={loading}
        configIncomplete={configIncomplete}
        model={model}
        copiedIdx={copiedIdx}
        copyCodeLabel={copyCodeLabel}
        copiedCodeLabel={copiedCodeLabel}
        copyLabel={copyLabel}
        copiedLabel={copiedLabel}
        commonCopyLabel={commonCopyLabel}
        regenerateLabel={regenerateLabel}
        onScroll={handleMessagesScroll}
        onOpenLink={handleOpenLink}
        onCopy={handleCopyMessage}
        onRegenerate={handleRegenerate}
        onStop={handleStopClick}
        t={t}
      />

      {displayedPilotRun && (
        <div className="px-3 py-2 shrink-0 border-t border-[var(--aether-border)] bg-tonal-surface-low">
          <PilotRunTimeline
            run={displayedPilotRun}
            onCancel={handleCancelPilotRun}
            onDismiss={handleDismissPilotRun}
            tl={tl}
          />
        </div>
      )}

      <AiComposer
        textareaRef={textareaRef} input={input} onChangeInput={setInput}
        onSubmit={handleSubmitForm} onStop={handleStopClick} loading={loading}
        configIncomplete={configIncomplete} canUsePageContext={canUsePageContext}
        includeContext={includeContext} onChangeIncludeContext={setIncludeContext}
        activeHost={activeHost} eligibleContextTabs={eligibleContextTabs}
        selectedContextTabIds={selectedContextTabIds}
        onToggleContextTab={handleToggleContextTab} onRemoveContextTab={handleRemoveContextTab}
        isPrivateMode={isPrivateMode} activePosture={activePosture}
        pilotAgentMode={controls.pilotAgentMode} onChangePilotAgentMode={controls.setPilotAgentMode}
        pilotMaxSteps={controls.pilotMaxSteps} onChangePilotMaxSteps={controls.setPilotMaxSteps}
        attachments={vision.attachments} capturingTab={vision.capturing} canCaptureTab={isWebPage}
        onCaptureTab={() => void vision.captureActiveTab()}
        onAddImageFiles={(files) => void vision.addFiles(files)}
        onRemoveAttachment={vision.removeAttachment}
        lang={lang} t={t} tl={tl}
      />

      <div className="px-3 pb-2 pt-0.5 flex items-center justify-between gap-2 text-micro text-chrome-muted bg-tonal-surface-low shrink-0">
        <span data-testid="ai-persistence-indicator" className={`inline-flex items-center gap-1 min-w-0 truncate ${isPrivateMode ? 'text-status-warning-fg font-medium' : 'text-chrome-muted'}`}>
          {isPrivateMode ? <EyeOff className="w-3 h-3 shrink-0" /> : <Database className="w-3 h-3 shrink-0 text-tonal-teal" />}
          <span className="truncate">{isPrivateMode ? tl('ai.privateMemoryOnly', 'Private mode — not saved') : tl('ai.historyPersisted', 'History saved locally')}</span>
        </span>
        {activePosture === 'assist' && !loading && (
          <span className="text-micro text-chrome-muted shrink-0">{t('pilot.dormantBadge')}</span>
        )}
      </div>
    </div>
  );
};
