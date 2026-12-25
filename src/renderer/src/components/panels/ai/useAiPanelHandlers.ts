import { useCallback, useEffect, useRef } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { AiImageAttachment, AiPosture, Tab } from '@shared/types';
import { getHostname } from '../../../utils/format';
import { fireAndForgetIpc } from '../../../utils/ipcHelpers';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import {
  AI_MAX_CONTEXT_TABS,
  sanitizeContextTabIds,
  type PanelChatMessage,
} from './aiChatUtils';

interface UseAiPanelSendHandlersArgs {
  api: AetherAPI;
  input: string;
  activeTab: Tab | null;
  activeTabId: string | null;
  activePosture: Exclude<AiPosture, 'pure'>;
  canUsePageContext: boolean;
  loading: boolean;
  configIncomplete: boolean;
  sessionKey: string;
  lang: string;
  attachments: AiImageAttachment[];
  clearAttachments: () => void;
  pilotAgentMode: boolean;
  startingPilotRun: boolean;
  startPilotRun: (goal: string, tabId?: string | null) => Promise<boolean>;
  messagesRef: React.RefObject<PanelChatMessage[]>;
  sessionKeyRef: React.RefObject<string>;
  isPrivateModeRef: React.RefObject<boolean>;
  activeTabIdRef: React.RefObject<string | null>;
  eligibleContextTabsRef: React.RefObject<Tab[]>;
  loadingRef: React.RefObject<boolean>;
  langRef: React.RefObject<string>;
  configIncompleteRef: React.RefObject<boolean>;
  setInput: React.Dispatch<React.SetStateAction<string>>;
  setConfirmClear: React.Dispatch<React.SetStateAction<boolean>>;
  setCopiedIdx: React.Dispatch<React.SetStateAction<number | null>>;
  setSelectedContextTabIds: React.Dispatch<React.SetStateAction<string[]>>;
  setSessionMessages: (
    key: string,
    updater: PanelChatMessage[] | ((prev: PanelChatMessage[]) => PanelChatMessage[])
  ) => void;
  runChatRequest: (
    historyToSend: PanelChatMessage[],
    targetSessionKey: string,
    isTargetPrivate: boolean,
    overrides?: {
      includeContext?: boolean;
      contextTabIds?: readonly string[];
      includeMemory?: boolean;
      attachments?: AiImageAttachment[];
    }
  ) => Promise<void>;
  runSummarizeRequest: (
    targetTabId: string,
    targetLang: string,
    targetSessionKey: string
  ) => Promise<void>;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
  tl: (key: string, fallback: string) => string;
}

export function useAiPanelSendHandlers({
  api,
  input,
  activeTab,
  activeTabId,
  activePosture,
  canUsePageContext,
  loading,
  configIncomplete,
  sessionKey,
  lang,
  attachments,
  clearAttachments,
  pilotAgentMode,
  startingPilotRun,
  startPilotRun,
  messagesRef,
  sessionKeyRef,
  isPrivateModeRef,
  activeTabIdRef,
  eligibleContextTabsRef,
  loadingRef,
  langRef,
  configIncompleteRef,
  setInput,
  setConfirmClear,
  setCopiedIdx,
  setSelectedContextTabIds,
  setSessionMessages,
  runChatRequest,
  runSummarizeRequest,
  showToast,
  t,
  tl,
}: UseAiPanelSendHandlersArgs) {
  const copyTimerRef = useRef<number | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
        copyTimerRef.current = null;
      }
    };
  }, []);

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
        opts?.attachments ?? (overrideText === undefined ? attachments : []);
      const rawText = (overrideText ?? input).trim();
      const text =
        rawText ||
        (pendingAttachments.length > 0
          ? tl('ai.visionDefaultPrompt', 'Analyze the attached image(s).')
          : '');
      if (!text || loadingRef.current || configIncompleteRef.current) return;
      const targetSessionKey = sessionKeyRef.current;
      const targetPrivate = isPrivateModeRef.current;
      const launchPilotAgent =
        pendingAttachments.length === 0 &&
        activePosture === 'pilot' &&
        !targetPrivate &&
        pilotAgentMode;
      if (launchPilotAgent && startingPilotRun) return;
      const nextHistory: PanelChatMessage[] = [
        ...messagesRef.current,
        {
          role: 'user' as const,
          content: text,
          timestamp: Date.now(),
          ...(pendingAttachments.length > 0 ? { attachmentCount: pendingAttachments.length } : {}),
        },
      ];
      setSessionMessages(targetSessionKey, nextHistory);
      if (overrideText === undefined) {
        setInput('');
        if (pendingAttachments.length > 0) clearAttachments();
      }
      setConfirmClear(false);
      if (launchPilotAgent) {
        await startPilotRun(text, activeTabIdRef.current);
        return;
      }
      await runChatRequest(nextHistory, targetSessionKey, targetPrivate, {
        ...opts,
        ...(pendingAttachments.length > 0 ? { attachments: pendingAttachments } : {}),
      });
    },
    [
      input,
      attachments,
      clearAttachments,
      tl,
      activePosture,
      pilotAgentMode,
      startingPilotRun,
      startPilotRun,
      setSessionMessages,
      runChatRequest,
      loadingRef,
      configIncompleteRef,
      sessionKeyRef,
      isPrivateModeRef,
      messagesRef,
      activeTabIdRef,
      setInput,
      setConfirmClear,
    ]
  );

  const handleSummarize = useCallback(async () => {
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
  }, [
    activeTabId,
    canUsePageContext,
    loading,
    configIncomplete,
    activeTab?.title,
    activeTab?.url,
    lang,
    sessionKey,
    setSessionMessages,
    setConfirmClear,
    runSummarizeRequest,
    t,
  ]);

  const handleRegenerate = useCallback(
    async (assistantIdx: number) => {
      if (loadingRef.current || configIncompleteRef.current) return;
      const curMessages = messagesRef.current;
      const targetSessionKey = sessionKeyRef.current;
      const isTargetPrivate = isPrivateModeRef.current;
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
      const summarizeLang =
        assistantMsg?.summarizeLang ?? userTrigger?.summarizeLang ?? langRef.current;
      if (
        (assistantMsg?.kind === 'summarize' || userTrigger?.kind === 'summarize') &&
        summarizeTabId &&
        !isTargetPrivate
      ) {
        await runSummarizeRequest(summarizeTabId, summarizeLang, targetSessionKey);
        return;
      }
      await runChatRequest(baseHistory, targetSessionKey, isTargetPrivate);
    },
    [
      setSessionMessages,
      runSummarizeRequest,
      runChatRequest,
      loadingRef,
      configIncompleteRef,
      messagesRef,
      sessionKeyRef,
      isPrivateModeRef,
      activeTabIdRef,
      langRef,
    ]
  );

  const handleCopyMessage = useCallback(
    async (idx: number, content: string) => {
      try {
        if (navigator.clipboard?.writeText) {
          await navigator.clipboard.writeText(content);
          if (!mountedRef.current) return;
          setCopiedIdx(idx);
          showToast(t('ai.copied'), 'success');
          if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
          copyTimerRef.current = window.setTimeout(() => {
            copyTimerRef.current = null;
            if (mountedRef.current) setCopiedIdx((cur) => (cur === idx ? null : cur));
          }, 1500);
        }
      } catch (err) {
        logIgnoredError('AiAssistantPanel.copyMessage', err);
        if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
      }
    },
    [showToast, t, setCopiedIdx]
  );

  const handleOpenLink = useCallback(
    (url: string) => {
      fireAndForgetIpc(api.tabs.create({ url, activate: true }), {
        label: 'AiAssistantPanel.openLink',
        notify: showToast,
        errorMessage: t('common.actionFailed'),
      });
    },
    [api, showToast, t]
  );

  const handleToggleContextTab = useCallback(
    (tabId: string) => {
      if (isPrivateModeRef.current) return;
      setSelectedContextTabIds((prev) => {
        if (prev.includes(tabId)) return prev.filter((id) => id !== tabId);
        if (prev.length >= AI_MAX_CONTEXT_TABS) return prev;
        return sanitizeContextTabIds(
          [...prev, tabId],
          eligibleContextTabsRef.current,
          AI_MAX_CONTEXT_TABS
        );
      });
    },
    [isPrivateModeRef, eligibleContextTabsRef, setSelectedContextTabIds]
  );

  const handleRemoveContextTab = useCallback(
    (tabId: string) => {
      setSelectedContextTabIds((prev) => prev.filter((id) => id !== tabId));
    },
    [setSelectedContextTabIds]
  );

  const handleCompareWork = useCallback(() => {
    const workTabs = eligibleContextTabsRef.current.slice(0, AI_MAX_CONTEXT_TABS);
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
  }, [eligibleContextTabsRef, setSelectedContextTabIds, handleSend, t]);

  return {
    handleSend,
    handleSummarize,
    handleRegenerate,
    handleCopyMessage,
    handleOpenLink,
    handleToggleContextTab,
    handleRemoveContextTab,
    handleCompareWork,
  };
}
