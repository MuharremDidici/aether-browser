import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { AiChatMessage, AiImageAttachment, Tab, Workspace } from '@shared/types';
import { isInternalUrl } from '../../../utils/format';
import { fireAndForgetIpc } from '../../../utils/ipcHelpers';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import {
  AI_MAX_CONTEXT_TABS,
  applyChunkToMessages,
  capMessages,
  loadSavedMessages,
  normalizeChatHistoryForApi,
  persistNormalMessages,
  pruneClosedPrivateChats,
  sanitizeContextTabIds,
  type ActiveStreamMeta,
  type ExtendedAiRequestOptions,
  type PanelChatMessage,
  type PendingStreamChunk,
} from './aiChatUtils';

interface RunChatOverrides {
  includeContext?: boolean;
  contextTabIds?: readonly string[];
  includeMemory?: boolean;
  attachments?: AiImageAttachment[];
}

interface UseAiStreamsOptions {
  api: AetherAPI;
  tabs: Tab[];
  workspaces: Workspace[];
  activeTabId: string | null;
  isPrivateMode: boolean;
  isWebPage: boolean;
  includeContext: boolean;
  includeMemory?: boolean;
  selectedContextTabIds?: readonly string[];
  sessionKey: string;
  privateSessionKey: string;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

interface ExecuteAiRequestConfig {
  targetSessionKey: string;
  requestIdPrefix: 'ai' | 'ai-sum';
  meta: Omit<ActiveStreamMeta, 'sessionKey' | 'seq'>;
  placeholderMessage: Omit<PanelChatMessage, 'timestamp' | 'isStreaming' | 'requestId'>;
  streamMessages: AiChatMessage[];
  streamOptions: Omit<ExtendedAiRequestOptions, 'requestId'>;
  unavailableErrorKey: string;
  requestFailedErrorKey: string;
  runNonStreaming: (
    requestId: string
  ) => Promise<{ ok: boolean; error?: string; message?: string }>;
  buildNonStreamingMessage: (message: string) => PanelChatMessage;
}

const STREAM_PERSIST_DEBOUNCE_MS = 500;

export function useAiStreams({
  api,
  tabs,
  workspaces,
  activeTabId,
  isPrivateMode,
  isWebPage,
  includeContext,
  includeMemory = true,
  selectedContextTabIds = [],
  sessionKey,
  privateSessionKey,
  showToast,
  t,
}: UseAiStreamsOptions) {
  const apiRef = useRef(api);
  const tRef = useRef(t);
  const showToastRef = useRef(showToast);
  const sessionKeyRef = useRef(sessionKey);
  const mountedRef = useRef(true);
  const normalHydratedRef = useRef(!isPrivateMode);
  const hasPersistedOnceRef = useRef(false);

  const [normalMessages, setNormalMessages] = useState<PanelChatMessage[]>(() =>
    isPrivateMode ? [] : loadSavedMessages()
  );
  const normalMessagesRef = useRef<PanelChatMessage[]>(normalMessages);
  useLayoutEffect(() => {
    apiRef.current = api;
    tRef.current = t;
    showToastRef.current = showToast;
    sessionKeyRef.current = sessionKey;
    normalMessagesRef.current = normalMessages;
  }, [api, t, showToast, sessionKey, normalMessages]);
  const [privateChats, setPrivateChats] = useState<Record<string, PanelChatMessage[]>>({});
  const [loadingBySession, setLoadingBySession] = useState<Record<string, boolean>>({});
  const [errorBanner, setErrorBanner] = useState<string | null>(null);
  const [stoppedNotice, setStoppedNotice] = useState(false);

  const requestSeqBySessionRef = useRef<Record<string, number>>({});
  const activeRequestIdBySessionRef = useRef<Record<string, string | undefined>>({});
  const streamMetaByRequestIdRef = useRef<Record<string, ActiveStreamMeta>>({});
  const pendingStreamChunksRef = useRef<Map<string, PendingStreamChunk>>(new Map());
  const streamFlushRafRef = useRef<number | null>(null);
  const persistTimerRef = useRef<number | null>(null);
  const forcePersistNextRef = useRef(false);
  const autoScrollPausedRef = useRef(false);

  const isNormalStreaming = Boolean(loadingBySession.normal);

  const setSessionMessages = useCallback(
    (
      targetSessionKey: string,
      updater: PanelChatMessage[] | ((prev: PanelChatMessage[]) => PanelChatMessage[])
    ) => {
      if (!mountedRef.current) return;
      if (targetSessionKey === 'normal') {
        setNormalMessages((prev) => {
          const next = capMessages(typeof updater === 'function' ? updater(prev) : updater);
          normalMessagesRef.current = next;
          return next;
        });
      } else {
        setPrivateChats((prev) => {
          const current = prev[targetSessionKey] ?? [];
          const next = capMessages(typeof updater === 'function' ? updater(current) : updater);
          return { ...prev, [targetSessionKey]: next };
        });
      }
    },
    []
  );

  const flushPendingStreamChunks = useCallback(
    (onlyRequestId?: string) => {
      if (streamFlushRafRef.current !== null && !onlyRequestId) {
        window.cancelAnimationFrame(streamFlushRafRef.current);
        streamFlushRafRef.current = null;
      }
      if (!mountedRef.current) return;
      const pending = pendingStreamChunksRef.current;
      if (pending.size === 0) return;

      const entries: PendingStreamChunk[] = [];
      if (onlyRequestId) {
        const single = pending.get(onlyRequestId);
        if (!single) return;
        pending.delete(onlyRequestId);
        entries.push(single);
      } else {
        for (const chunk of pending.values()) entries.push(chunk);
        pending.clear();
      }

      const bySession = new Map<
        string,
        Array<{ chunk: PendingStreamChunk; meta: ActiveStreamMeta }>
      >();
      for (const chunk of entries) {
        const meta = streamMetaByRequestIdRef.current[chunk.requestId];
        if (!meta || requestSeqBySessionRef.current[meta.sessionKey] !== meta.seq) continue;
        const bucket = bySession.get(meta.sessionKey) ?? [];
        bucket.push({ chunk, meta });
        bySession.set(meta.sessionKey, bucket);
      }

      for (const [targetKey, items] of bySession.entries()) {
        setSessionMessages(targetKey, (prev) => {
          let next = prev;
          for (const { chunk, meta } of items) {
            next = applyChunkToMessages(next, chunk, meta);
          }
          return next;
        });
      }
    },
    [setSessionMessages]
  );

  const scheduleStreamFlush = useCallback(() => {
    if (streamFlushRafRef.current !== null || !mountedRef.current) return;
    streamFlushRafRef.current = window.requestAnimationFrame(() => {
      streamFlushRafRef.current = null;
      flushPendingStreamChunks();
    });
  }, [flushPendingStreamChunks]);

  const flushPersistNow = useCallback(() => {
    if (persistTimerRef.current !== null) {
      window.clearTimeout(persistTimerRef.current);
      persistTimerRef.current = null;
    }
    if (!normalHydratedRef.current) return;
    const msgs = normalMessagesRef.current;
    if (msgs.length === 0 && !hasPersistedOnceRef.current) return;
    persistNormalMessages(msgs);
    if (msgs.length > 0) hasPersistedOnceRef.current = true;
  }, []);

  // Hydrate normal chat lazily when switching back from Private Mode, preserving any unseen pilot/in-memory messages
  useEffect(() => {
    setErrorBanner(null);
    setStoppedNotice(false);
    autoScrollPausedRef.current = false;
    if (isPrivateMode) {
      if (persistTimerRef.current !== null) {
        window.clearTimeout(persistTimerRef.current);
        persistTimerRef.current = null;
      }
      return;
    }
    if (!normalHydratedRef.current) {
      normalHydratedRef.current = true;
      const saved = loadSavedMessages();
      const inMemory = normalMessagesRef.current;
      if (saved.length > 0 || inMemory.length > 0) {
        const seenReqIds = new Set(
          saved.map((m) => m.requestId).filter((id): id is string => Boolean(id))
        );
        const unseen = inMemory.filter(
          (m) => m.requestId?.startsWith('pilot:') && !seenReqIds.has(m.requestId)
        );
        const merged = capMessages(
          unseen.length > 0 ? [...saved, ...unseen] : saved.length > 0 ? saved : inMemory
        );
        if (unseen.length > 0) {
          forcePersistNextRef.current = true;
        }
        normalMessagesRef.current = merged;
        setNormalMessages(merged);
      }
    }
  }, [sessionKey, isPrivateMode]);

  // Prune in-memory private chats whenever private tabs or workspaces close
  useEffect(() => {
    const openTabIds = new Set(tabs.map((tab) => tab.id));
    const openWorkspaceIds = new Set(workspaces.map((ws) => ws.id));
    setPrivateChats((prev) => {
      if (Object.keys(prev).length === 0) return prev;
      return pruneClosedPrivateChats(prev, openTabIds, openWorkspaceIds);
    });
  }, [tabs, workspaces]);

  // Pause localStorage writes during streaming; debounce 500ms while idle and flush on completion/unmount
  useEffect(() => {
    if (isPrivateMode || !normalHydratedRef.current) return;
    if (normalMessages.length === 0 && !hasPersistedOnceRef.current) return;
    if (isNormalStreaming) {
      if (persistTimerRef.current !== null) {
        window.clearTimeout(persistTimerRef.current);
        persistTimerRef.current = null;
      }
      return;
    }
    if (forcePersistNextRef.current || normalMessages.length === 0) {
      forcePersistNextRef.current = false;
      flushPersistNow();
      return;
    }
    if (persistTimerRef.current !== null) {
      window.clearTimeout(persistTimerRef.current);
    }
    persistTimerRef.current = window.setTimeout(() => {
      persistTimerRef.current = null;
      flushPersistNow();
    }, STREAM_PERSIST_DEBOUNCE_MS);
  }, [normalMessages, isPrivateMode, isNormalStreaming, flushPersistNow]);

  // Unmount cleanup: never call setState; fold pending normal chunks into ref, flush storage, cancel rAF & active streams
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (streamFlushRafRef.current !== null) {
        window.cancelAnimationFrame(streamFlushRafRef.current);
        streamFlushRafRef.current = null;
      }
      const pending = pendingStreamChunksRef.current;
      if (pending.size > 0) {
        let nextNormal = normalMessagesRef.current;
        let normalDirty = false;
        for (const chunk of pending.values()) {
          const meta = streamMetaByRequestIdRef.current[chunk.requestId];
          if (!meta || meta.sessionKey !== 'normal') continue;
          if (requestSeqBySessionRef.current[meta.sessionKey] !== meta.seq) continue;
          nextNormal = applyChunkToMessages(nextNormal, chunk, meta);
          normalDirty = true;
        }
        if (normalDirty) normalMessagesRef.current = nextNormal;
        pending.clear();
      }
      flushPersistNow();
      const activeIds = Object.values(activeRequestIdBySessionRef.current).filter(
        (id): id is string => Boolean(id)
      );
      activeRequestIdBySessionRef.current = {};
      streamMetaByRequestIdRef.current = {};
      for (const reqId of activeIds) {
        void apiRef.current.ai
          .cancel?.(reqId)
          ?.catch((err) => logIgnoredError('useAiStreams.cancel', err));
      }
    };
  }, [flushPersistNow]);

  // Stream listeners read t/showToast via refs so locale changes never tear down active streams
  useEffect(() => {
    const unsubChunk = api.on?.aiStreamChunk?.((payload) => {
      if (!mountedRef.current) return;
      const meta = streamMetaByRequestIdRef.current[payload.requestId];
      if (!meta || requestSeqBySessionRef.current[meta.sessionKey] !== meta.seq) {
        return;
      }
      const existing = pendingStreamChunksRef.current.get(payload.requestId);
      pendingStreamChunksRef.current.set(payload.requestId, {
        requestId: payload.requestId,
        fullText: payload.fullText || '',
        delta: payload.fullText ? '' : `${existing?.delta ?? ''}${payload.delta}`,
      });
      scheduleStreamFlush();
    });

    const unsubDone = api.on?.aiStreamDone?.((payload) => {
      const meta = streamMetaByRequestIdRef.current[payload.requestId];
      if (!meta) return;
      flushPendingStreamChunks(payload.requestId);
      delete streamMetaByRequestIdRef.current[payload.requestId];
      pendingStreamChunksRef.current.delete(payload.requestId);
      if (activeRequestIdBySessionRef.current[meta.sessionKey] === payload.requestId) {
        delete activeRequestIdBySessionRef.current[meta.sessionKey];
      }
      if (!mountedRef.current || requestSeqBySessionRef.current[meta.sessionKey] !== meta.seq) {
        return;
      }
      if (meta.sessionKey === 'normal') {
        forcePersistNextRef.current = true;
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
        next[idx] = { ...existing, content: finalContent, isStreaming: false };
        return next;
      });

      if (payload.ok) return;
      if (payload.cancelled) {
        if (sessionKeyRef.current === meta.sessionKey) setStoppedNotice(true);
        return;
      }
      const errMsg = payload.error || tRef.current('ai.requestFailed');
      if (sessionKeyRef.current === meta.sessionKey) setErrorBanner(errMsg);
      showToastRef.current(errMsg, 'error');
    });

    return () => {
      unsubChunk?.();
      unsubDone?.();
    };
  }, [api, flushPendingStreamChunks, scheduleStreamFlush, setSessionMessages]);

  const executeAiRequest = useCallback(
    async ({
      targetSessionKey,
      requestIdPrefix,
      meta,
      placeholderMessage,
      streamMessages,
      streamOptions,
      unavailableErrorKey,
      requestFailedErrorKey,
      runNonStreaming,
      buildNonStreamingMessage,
    }: ExecuteAiRequestConfig) => {
      const seq = (requestSeqBySessionRef.current[targetSessionKey] ?? 0) + 1;
      requestSeqBySessionRef.current[targetSessionKey] = seq;
      const requestId = `${requestIdPrefix}-${Date.now()}-${seq}`;
      const previousRequestId = activeRequestIdBySessionRef.current[targetSessionKey];
      if (previousRequestId && previousRequestId !== requestId) {
        delete streamMetaByRequestIdRef.current[previousRequestId];
        pendingStreamChunksRef.current.delete(previousRequestId);
        fireAndForgetIpc(api.ai.cancel?.(previousRequestId), {
          label: 'useAiStreams.cancelReplaced',
        });
      }
      activeRequestIdBySessionRef.current[targetSessionKey] = requestId;
      autoScrollPausedRef.current = false;
      if (mountedRef.current) {
        setLoadingBySession((prev) => ({ ...prev, [targetSessionKey]: true }));
        setErrorBanner(null);
        setStoppedNotice(false);
      }

      const clearStreamTracking = () => {
        delete streamMetaByRequestIdRef.current[requestId];
        pendingStreamChunksRef.current.delete(requestId);
        if (activeRequestIdBySessionRef.current[targetSessionKey] === requestId) {
          delete activeRequestIdBySessionRef.current[targetSessionKey];
        }
      };

      const canStream =
        typeof api.ai.chatStream === 'function' &&
        typeof api.on?.aiStreamChunk === 'function' &&
        typeof api.on?.aiStreamDone === 'function';

      if (canStream) {
        streamMetaByRequestIdRef.current[requestId] = {
          sessionKey: targetSessionKey,
          seq,
          ...meta,
        };
        setSessionMessages(targetSessionKey, (prev) => [
          ...prev,
          {
            ...placeholderMessage,
            timestamp: Date.now(),
            isStreaming: true,
            requestId,
          },
        ]);
        try {
          const res = await api.ai.chatStream(streamMessages, {
            ...streamOptions,
            requestId,
          });
          if (requestSeqBySessionRef.current[targetSessionKey] !== seq) {
            delete streamMetaByRequestIdRef.current[requestId];
            pendingStreamChunksRef.current.delete(requestId);
            setSessionMessages(targetSessionKey, (prev) =>
              prev.filter((m) => !(m.requestId === requestId && m.isStreaming && !m.content))
            );
            return;
          }
          if (!res.ok) {
            clearStreamTracking();
            if (targetSessionKey === 'normal') forcePersistNextRef.current = true;
            if (mountedRef.current) {
              setLoadingBySession((prev) => ({ ...prev, [targetSessionKey]: false }));
              setSessionMessages(targetSessionKey, (prev) =>
                prev.filter((m) => !(m.requestId === requestId && !m.content))
              );
              if (!res.cancelled) {
                const errMsg = res.error || tRef.current(unavailableErrorKey);
                if (sessionKeyRef.current === targetSessionKey) setErrorBanner(errMsg);
                showToastRef.current(errMsg, 'error');
              }
            }
          }
        } catch (err) {
          clearStreamTracking();
          setSessionMessages(targetSessionKey, (prev) =>
            prev.filter((m) => !(m.requestId === requestId && !m.content))
          );
          if (!mountedRef.current || requestSeqBySessionRef.current[targetSessionKey] !== seq) {
            return;
          }
          if (targetSessionKey === 'normal') forcePersistNextRef.current = true;
          setLoadingBySession((prev) => ({ ...prev, [targetSessionKey]: false }));
          const msg = err instanceof Error ? err.message : tRef.current(requestFailedErrorKey);
          if (sessionKeyRef.current === targetSessionKey) setErrorBanner(msg);
          showToastRef.current(msg, 'error');
        }
        return;
      }

      try {
        const res = await runNonStreaming(requestId);
        if (!mountedRef.current || requestSeqBySessionRef.current[targetSessionKey] !== seq) {
          return;
        }
        if (!res.ok) {
          const errMsg = res.error || res.message || tRef.current(unavailableErrorKey);
          if (sessionKeyRef.current === targetSessionKey) setErrorBanner(errMsg);
          showToastRef.current(errMsg, 'error');
          return;
        }
        if (targetSessionKey === 'normal') forcePersistNextRef.current = true;
        setSessionMessages(targetSessionKey, (prev) => [
          ...prev,
          buildNonStreamingMessage(res.message ?? ''),
        ]);
      } catch (err) {
        if (!mountedRef.current || requestSeqBySessionRef.current[targetSessionKey] !== seq) {
          return;
        }
        const msg = err instanceof Error ? err.message : tRef.current(requestFailedErrorKey);
        if (sessionKeyRef.current === targetSessionKey) setErrorBanner(msg);
        showToastRef.current(msg, 'error');
      } finally {
        if (activeRequestIdBySessionRef.current[targetSessionKey] === requestId) {
          delete activeRequestIdBySessionRef.current[targetSessionKey];
        }
        if (mountedRef.current && requestSeqBySessionRef.current[targetSessionKey] === seq) {
          setLoadingBySession((prev) => ({ ...prev, [targetSessionKey]: false }));
        }
      }
    },
    [api, setSessionMessages]
  );

  const runChatRequest = useCallback(
    async (
      historyToSend: PanelChatMessage[],
      targetSessionKey: string,
      isTargetPrivate: boolean,
      overrides?: RunChatOverrides
    ) => {
      const effectiveIncludeContext = overrides?.includeContext ?? includeContext;
      const eligibleTabs = isTargetPrivate
        ? []
        : tabs.filter((tab) => !tab.isPrivate && !isInternalUrl(tab.url));
      const explicitOverrideIds = overrides?.contextTabIds !== undefined;
      const rawTabIds = explicitOverrideIds
        ? (overrides?.contextTabIds ?? [])
        : selectedContextTabIds;
      let contextTabIds = isTargetPrivate
        ? []
        : sanitizeContextTabIds(rawTabIds, eligibleTabs, AI_MAX_CONTEXT_TABS);
      if (
        !isTargetPrivate &&
        !explicitOverrideIds &&
        contextTabIds.length > 0 &&
        effectiveIncludeContext &&
        isWebPage &&
        activeTabId
      ) {
        contextTabIds = sanitizeContextTabIds(
          [activeTabId, ...contextTabIds],
          eligibleTabs,
          AI_MAX_CONTEXT_TABS
        );
      }
      const allowActiveTabContext = !isTargetPrivate && effectiveIncludeContext && isWebPage;
      const allowContext = allowActiveTabContext || contextTabIds.length > 0;
      const effectiveIncludeMemory = isTargetPrivate
        ? false
        : (overrides?.includeMemory ?? includeMemory);
      const effectiveAttachments = overrides?.attachments?.length
        ? overrides.attachments
        : undefined;
      const requestOptions: Omit<ExtendedAiRequestOptions, 'requestId'> = {
        tabId: allowActiveTabContext
          ? (activeTabId ?? undefined)
          : (contextTabIds[0] ?? undefined),
        includePageContext: allowContext,
        ...(contextTabIds.length > 0 ? { contextTabIds } : {}),
        includeMemory: effectiveIncludeMemory,
        ...(effectiveAttachments ? { attachments: effectiveAttachments } : {}),
      };
      const apiHistory = normalizeChatHistoryForApi(historyToSend);
      await executeAiRequest({
        targetSessionKey,
        requestIdPrefix: 'ai',
        meta: { kind: 'chat' },
        placeholderMessage: { role: 'assistant', content: '' },
        streamMessages: apiHistory,
        streamOptions: requestOptions,
        unavailableErrorKey: 'ai.unavailable',
        requestFailedErrorKey: 'ai.requestFailed',
        runNonStreaming: (requestId) => api.ai.chat(apiHistory, { ...requestOptions, requestId }),
        buildNonStreamingMessage: (message) => ({
          role: 'assistant',
          content: message,
          timestamp: Date.now(),
        }),
      });
    },
    [
      api,
      includeContext,
      includeMemory,
      isWebPage,
      activeTabId,
      tabs,
      selectedContextTabIds,
      executeAiRequest,
    ]
  );

  const runSummarizeRequest = useCallback(
    async (targetTabId: string, targetLang: string, targetSessionKey: string) => {
      await executeAiRequest({
        targetSessionKey,
        requestIdPrefix: 'ai-sum',
        meta: {
          kind: 'summarize',
          summarizeTabId: targetTabId,
          summarizeLang: targetLang,
        },
        placeholderMessage: {
          role: 'assistant',
          content: '',
          kind: 'summarize',
          summarizeTabId: targetTabId,
          summarizeLang: targetLang,
        },
        streamMessages: [],
        streamOptions: {
          tabId: targetTabId,
          includePageContext: true,
          summarizeLang: targetLang,
        },
        unavailableErrorKey: 'ai.summarizeFailed',
        requestFailedErrorKey: 'ai.summarizeFailed',
        runNonStreaming: () => api.ai.summarizeTab(targetTabId, targetLang),
        buildNonStreamingMessage: (message) => ({
          role: 'assistant',
          content: message,
          timestamp: Date.now(),
          kind: 'summarize',
          summarizeTabId: targetTabId,
          summarizeLang: targetLang,
        }),
      });
    },
    [api, executeAiRequest]
  );

  const handleStop = useCallback(
    (showNotice = true) => {
      const targetSessionKey = sessionKeyRef.current;
      const activeRequestId = activeRequestIdBySessionRef.current[targetSessionKey];
      if (activeRequestId) {
        flushPendingStreamChunks(activeRequestId);
        delete streamMetaByRequestIdRef.current[activeRequestId];
        pendingStreamChunksRef.current.delete(activeRequestId);
      }
      delete activeRequestIdBySessionRef.current[targetSessionKey];
      requestSeqBySessionRef.current[targetSessionKey] =
        (requestSeqBySessionRef.current[targetSessionKey] ?? 0) + 1;
      if (targetSessionKey === 'normal') {
        forcePersistNextRef.current = true;
      }
      if (mountedRef.current) {
        setLoadingBySession((prev) => ({ ...prev, [targetSessionKey]: false }));
        setSessionMessages(targetSessionKey, (prev) =>
          prev.flatMap((m) => {
            if (!m.isStreaming) return [m];
            if (!m.content.trim()) return [];
            return [{ ...m, isStreaming: false }];
          })
        );
        if (showNotice) setStoppedNotice(true);
      }
      if (activeRequestId) {
        fireAndForgetIpc(api.ai.cancel?.(activeRequestId), { label: 'useAiStreams.cancel' });
      }
    },
    [api, flushPendingStreamChunks, setSessionMessages]
  );

  const messages = isPrivateMode ? (privateChats[privateSessionKey] ?? []) : normalMessages;
  const loading = Boolean(loadingBySession[sessionKey]);

  return {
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
  };
}
