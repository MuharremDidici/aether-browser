import { useEffect, useRef } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { Tab } from '@shared/types';
import { useLatestRef } from '../../../hooks/useLatestRef';
import {
  AI_PREFILL_PROMPT_EVENT,
  AI_SUBMIT_PROMPT_EVENT,
  clearPendingAiPrompt,
  consumePendingAiPrompt,
  type AiSubmitPromptDetail,
} from '../../../utils/aiPromptHandoff';
import { AI_MAX_CONTEXT_TABS, sanitizeContextTabIds } from './aiChatUtils';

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
  const tRef = useLatestRef(t);
  const openRewriteRef = useLatestRef(openRewrite);
  const setInputRef = useLatestRef(setInput);
  const setSelectedContextTabIdsRef = useLatestRef(setSelectedContextTabIds);
  const focusRafIdsRef = useRef<Set<number>>(new Set());

  useEffect(() => {
    const rafIds = focusRafIdsRef.current;
    const scheduleTextareaFocus = () => {
      const id = window.requestAnimationFrame(() => {
        rafIds.delete(id);
        textareaRef.current?.focus();
      });
      rafIds.add(id);
    };

    const consumePrompt = (incoming?: string, incomingTabIds?: readonly string[]) => {
      const pending = consumePendingAiPrompt(
        Boolean(isPrivateModeRef.current),
        activeTabIdRef.current
      );
      const text = incoming?.trim() || pending.prompt;
      const pendingTabIds =
        incomingTabIds && incomingTabIds.length > 0 ? incomingTabIds : pending.contextTabIds;

      if (!isPrivateModeRef.current && pendingTabIds.length > 0) {
        const merged = sanitizeContextTabIds(
          pendingTabIds,
          eligibleContextTabsRef.current ?? [],
          AI_MAX_CONTEXT_TABS
        );
        if (merged.length > 0) setSelectedContextTabIdsRef.current(merged);
      }

      if (!text) return;

      if (pending.submit && !incoming && !loadingRef.current && !configIncompleteRef.current) {
        const validTabIds = !isPrivateModeRef.current
          ? sanitizeContextTabIds(
              pendingTabIds,
              eligibleContextTabsRef.current ?? [],
              AI_MAX_CONTEXT_TABS
            )
          : [];
        setInputRef.current('');
        void handleSendRef.current?.(undefined, text, {
          includeContext: isPrivateModeRef.current ? false : validTabIds.length > 0,
          ...(validTabIds.length > 0 ? { contextTabIds: validTabIds } : {}),
        });
        return;
      }

      setInputRef.current(text);
      scheduleTextareaFocus();
    };

    consumePrompt();

    const onPrefill = (e: Event) => {
      const detail = (e as CustomEvent<string>).detail;
      consumePrompt(typeof detail === 'string' ? detail : undefined);
    };

    const onSubmitPrompt = (e: Event) => {
      const detail = (e as CustomEvent<AiSubmitPromptDetail>).detail;
      if (!detail || typeof detail !== 'object') return;
      if (detail.mode === 'rewrite' && detail.rewriteText?.trim()) {
        clearPendingAiPrompt(Boolean(isPrivateModeRef.current));
        openRewriteRef.current(detail.rewriteText.trim());
        return;
      }
      const prompt = typeof detail.prompt === 'string' ? detail.prompt.trim() : '';
      if (!prompt) return;
      clearPendingAiPrompt(Boolean(isPrivateModeRef.current));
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
        scheduleTextareaFocus();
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
        scheduleTextareaFocus();
      }
    });

    window.addEventListener(AI_PREFILL_PROMPT_EVENT, onPrefill);
    window.addEventListener(AI_SUBMIT_PROMPT_EVENT, onSubmitPrompt);
    return () => {
      window.removeEventListener(AI_PREFILL_PROMPT_EVENT, onPrefill);
      window.removeEventListener(AI_SUBMIT_PROMPT_EVENT, onSubmitPrompt);
      unsubInline?.();
      for (const id of rafIds) {
        window.cancelAnimationFrame(id);
      }
      rafIds.clear();
      // Intentionally do NOT clear unconsumed private prompts here so StrictMode
      // remounts and `api` reference changes never drop pending prompts.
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
    tRef,
    openRewriteRef,
    setInputRef,
    setSelectedContextTabIdsRef,
  ]);
}
