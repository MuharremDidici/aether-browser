import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import { buildRewriteInstruction, type AiRewriteMode } from './aiChatUtils';

interface RewriteState {
  text: string;
  tabId?: string;
  mode: AiRewriteMode;
  result: string;
  loading: boolean;
  error: string | null;
  copied: boolean;
}

interface UseAiRewriteOptions {
  api: AetherAPI;
  langRef: React.RefObject<string>;
  configIncompleteRef: React.RefObject<boolean>;
  handleSendRef: React.RefObject<
    (
      e?: React.FormEvent,
      overrideText?: string,
      opts?: { includeContext?: boolean; contextTabIds?: readonly string[] }
    ) => Promise<void>
  >;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
  tl: (key: string, fallback: string) => string;
}

export function useAiRewrite({
  api,
  langRef,
  configIncompleteRef,
  handleSendRef,
  showToast,
  t,
  tl,
}: UseAiRewriteOptions) {
  const [rewriteState, setRewriteState] = useState<RewriteState | null>(null);
  const rewriteReqSeqRef = useRef(0);
  const rewriteCopyTimerRef = useRef<number | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (rewriteCopyTimerRef.current !== null) {
        window.clearTimeout(rewriteCopyTimerRef.current);
        rewriteCopyTimerRef.current = null;
      }
    };
  }, []);

  const openRewrite = useCallback((text: string, tabId?: string) => {
    rewriteReqSeqRef.current += 1;
    setRewriteState({
      text,
      ...(tabId ? { tabId } : {}),
      mode: 'improve',
      result: '',
      loading: false,
      error: null,
      copied: false,
    });
  }, []);

  const resetRewrite = useCallback(() => {
    rewriteReqSeqRef.current += 1;
    setRewriteState(null);
  }, []);

  const handleRunRewrite = useCallback(
    async (mode: AiRewriteMode) => {
      if (!rewriteState || rewriteState.loading || configIncompleteRef.current) return;
      if (typeof api.ai.rewriteSelection !== 'function') {
        const fallbackPrompt = buildRewriteInstruction(
          rewriteState.text,
          mode,
          langRef.current ?? undefined
        );
        setRewriteState(null);
        await handleSendRef.current?.(undefined, fallbackPrompt, {
          includeContext: false,
          contextTabIds: [],
        });
        return;
      }
      const seq = ++rewriteReqSeqRef.current;
      setRewriteState((prev) =>
        prev ? { ...prev, mode, loading: true, error: null, copied: false } : null
      );
      try {
        const res = await api.ai.rewriteSelection({
          text: rewriteState.text,
          mode,
          tabId: rewriteState.tabId,
          lang: langRef.current ?? undefined,
        });
        if (!mountedRef.current || rewriteReqSeqRef.current !== seq) return;
        if (!res?.ok || !res.message?.trim()) {
          setRewriteState((prev) =>
            prev
              ? { ...prev, loading: false, error: res?.error || t('ai.requestFailed') }
              : null
          );
          return;
        }
        setRewriteState((prev) =>
          prev ? { ...prev, loading: false, result: res.message ?? '', error: null } : null
        );
      } catch (err) {
        if (!mountedRef.current || rewriteReqSeqRef.current !== seq) return;
        setRewriteState((prev) =>
          prev
            ? {
                ...prev,
                loading: false,
                error: err instanceof Error ? err.message : t('ai.requestFailed'),
              }
            : null
        );
      }
    },
    [api, rewriteState, configIncompleteRef, langRef, handleSendRef, t]
  );

  const handleCopyRewrite = useCallback(async () => {
    if (!rewriteState?.result) return;
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(rewriteState.result);
        if (!mountedRef.current) return;
        setRewriteState((prev) => (prev ? { ...prev, copied: true } : null));
        showToast(t('ai.copied'), 'success');
        if (rewriteCopyTimerRef.current !== null) window.clearTimeout(rewriteCopyTimerRef.current);
        rewriteCopyTimerRef.current = window.setTimeout(() => {
          rewriteCopyTimerRef.current = null;
          if (!mountedRef.current) return;
          setRewriteState((prev) => (prev ? { ...prev, copied: false } : null));
        }, 1500);
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  }, [rewriteState?.result, showToast, t]);

  const rewriteModes = useMemo<ReadonlyArray<{ id: AiRewriteMode; label: string }>>(
    () => [
      { id: 'improve', label: tl('ai.rewriteImprove', 'Improve') },
      { id: 'shorter', label: tl('ai.rewriteShorter', 'Shorter') },
      { id: 'formal', label: tl('ai.rewriteFormal', 'Formal') },
      { id: 'casual', label: tl('ai.rewriteCasual', 'Casual') },
      { id: 'fix-grammar', label: tl('ai.rewriteFixGrammar', 'Fix Grammar') },
    ],
    [tl]
  );

  return {
    rewriteState,
    rewriteModes,
    openRewrite,
    resetRewrite,
    handleRunRewrite,
    handleCopyRewrite,
  };
}
