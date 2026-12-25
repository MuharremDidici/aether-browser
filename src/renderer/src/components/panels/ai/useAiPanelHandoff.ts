import { useEffect, useRef } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { Tab } from '@shared/types';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import {
  clearPrivatePendingAiPrompt,
  consumePrivatePendingAiPrompt,
} from '../../../utils/pendingAiPrompt';
import {
  AI_MAX_CONTEXT_TABS,
  AI_PENDING_CONTEXT_TABS_KEY,
  AI_PENDING_PROMPT_KEY,
  AI_SUBMIT_PROMPT_EVENT,
  sanitizeContextTabIds,
  type AiSubmitPromptDetail,
} from './aiChatUtils';

interface UseAiPanelHandoffOptions {
  api: AetherAPI;
  isPrivateModeRef: React.RefObject<boolean>;
  activeTabIdRef: React.RefObject<string | null>;
  eligibleContextTabsRef: React.RefObject<Tab[]>;
  loadingRef: React.RefObject<boolean>;
  configIncompleteRef: React.RefObject<boolean>;
  textareaRef: React.RefObject<HTMLTextAreaElement | null>;
  handleSendRef: React.RefObject<
    (
      e?: React.FormEvent,
      overrideText?: string,
      opts?: { includeContext?: boolean; contextTabIds?: readonly string[] }
    ) => Promise<void>
  >;
  setInput: (val: string) => void;
  setSelectedContextTabIds: (ids: string[]) => void;
  openRewrite: (text: string, tabId?: string) => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export function useAiPanelHandoff({
  api,
  isPrivateModeRef,
  activeTabIdRef,
  eligibleContextTabsRef,
  loadingRef,
  configIncompleteRef,
  textareaRef,
  handleSendRef,
  setInput,
  setSelectedContextTabIds,
  openRewrite,
  t,
}: UseAiPanelHandoffOptions): void {
  const tRef = useRef(t);
  tRef.current = t;
  const openRewriteRef = useRef(openRewrite);
  openRewriteRef.current = openRewrite;
  const setInputRef = useRef(setInput);
  setInputRef.current = setInput;
  const setSelectedContextTabIdsRef = useRef(setSelectedContextTabIds);
  setSelectedContextTabIdsRef.current = setSelectedContextTabIds;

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
        } catch (err) {
          logIgnoredError('useAiPanelHandoff.consumeSessionStorage', err);
        }
        if (text) clearPrivatePendingAiPrompt();
      }
      if (!isPrivateModeRef.current) {
        const merged = sanitizeContextTabIds(
          incomingTabIds && incomingTabIds.length > 0 ? incomingTabIds : pendingTabIds,
          eligibleContextTabsRef.current ?? [],
          AI_MAX_CONTEXT_TABS
        );
        if (merged.length > 0) setSelectedContextTabIdsRef.current(merged);
      }
      if (text) {
        setInputRef.current(text);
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
        } catch (err) {
          logIgnoredError('useAiPanelHandoff.clearSessionStorage', err);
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
        openRewriteRef.current(detail.rewriteText.trim());
        return;
      }
      const prompt = typeof detail.prompt === 'string' ? detail.prompt.trim() : '';
      if (!prompt) return;
      clearPendingHandoff();
      const validTabIds =
        !isPrivateModeRef.current && Array.isArray(detail.contextTabIds)
          ? sanitizeContextTabIds(
              detail.contextTabIds,
              eligibleContextTabsRef.current ?? [],
              AI_MAX_CONTEXT_TABS
            )
          : [];
      if (validTabIds.length > 0) {
        setSelectedContextTabIdsRef.current(validTabIds);
      }
      if (!loadingRef.current && !configIncompleteRef.current) {
        setInputRef.current('');
        void handleSendRef.current?.(undefined, prompt, {
          ...(typeof detail.includeContext === 'boolean'
            ? { includeContext: isPrivateModeRef.current ? false : detail.includeContext }
            : {}),
          ...(validTabIds.length > 0 ? { contextTabIds: validTabIds } : {}),
        });
      } else {
        setInputRef.current(prompt);
        window.requestAnimationFrame(() => textareaRef.current?.focus());
      }
    };

    const unsubInline = api.on?.aiInlineAction?.((payload) => {
      if (!payload || typeof payload.text !== 'string') return;
      const snippet = payload.text.trim();
      if (!snippet) return;
      if (payload.action === 'rewrite') {
        openRewriteRef.current(snippet, payload.tabId);
        return;
      }
      const askPrompt = tRef.current('ai.explainSelectionPrompt', { text: snippet });
      const validTabIds =
        !isPrivateModeRef.current && payload.tabId
          ? sanitizeContextTabIds(
              [payload.tabId],
              eligibleContextTabsRef.current ?? [],
              AI_MAX_CONTEXT_TABS
            )
          : [];
      if (validTabIds.length > 0) {
        setSelectedContextTabIdsRef.current(validTabIds);
      }
      if (!loadingRef.current && !configIncompleteRef.current) {
        setInputRef.current('');
        void handleSendRef.current?.(undefined, askPrompt, {
          includeContext: validTabIds.length > 0,
          ...(validTabIds.length > 0 ? { contextTabIds: validTabIds } : {}),
        });
      } else {
        setInputRef.current(askPrompt);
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
    };
  }, [
    api,
    isPrivateModeRef,
    activeTabIdRef,
    eligibleContextTabsRef,
    loadingRef,
    configIncompleteRef,
    textareaRef,
    handleSendRef,
  ]);
}
