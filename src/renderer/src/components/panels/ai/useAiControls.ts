import { useCallback, useEffect, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { AiPosture, BrowserSettings, MemoryFact, Workspace } from '@shared/types';
import { AI_PROVIDER_DEFAULTS } from './aiChatUtils';
import type { AiProviderId } from './AiModelSwitcher';
import { isPilotRunActive, type PilotRunState } from './PilotRunTimeline';

type PilotRunStartParams = {
  goal: string;
  tabId?: string;
  maxSteps: number;
};

type PilotRunRpcResult = {
  ok?: boolean;
  run?: PilotRunState | null;
  error?: string;
};

type PilotRunEventsExt = {
  pilotStepUpdated?: (cb: (state: PilotRunState) => void) => () => void;
};

type PilotRunApiExt = {
  runStart?: (
    params: PilotRunStartParams
  ) => Promise<PilotRunRpcResult | PilotRunState | null | undefined>;
  runCancel?: (
    runId: string
  ) => Promise<PilotRunRpcResult | PilotRunState | null | undefined>;
};

function isPilotRunState(value: unknown): value is PilotRunState {
  if (!value || typeof value !== 'object') return false;
  const candidate = value as Record<string, unknown>;
  return (
    typeof candidate.runId === 'string' &&
    typeof candidate.status === 'string' &&
    Array.isArray(candidate.steps)
  );
}

export interface UseAiControlsOptions {
  api: AetherAPI;
  settings: BrowserSettings;
  activeWorkspace: Workspace | null;
  activePosture: Exclude<AiPosture, 'pure'>;
  provider: string;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export function useAiControls({
  api,
  settings,
  activeWorkspace,
  activePosture,
  provider,
  showToast,
  t,
}: UseAiControlsOptions) {
  const [switcherOpen, setSwitcherOpen] = useState(false);
  const [ollamaModels, setOllamaModels] = useState<string[]>([]);
  const [loadingModels, setLoadingModels] = useState(false);
  const [modelsError, setModelsError] = useState<string | null>(null);
  const [updatingModel, setUpdatingModel] = useState(false);
  const [tidyingTabs, setTidyingTabs] = useState(false);
  const [memoryOpen, setMemoryOpen] = useState(false);
  const [memories, setMemories] = useState<MemoryFact[]>([]);
  const [loadingMemories, setLoadingMemories] = useState(false);
  const [savingMemory, setSavingMemory] = useState(false);
  const [updatingPosture, setUpdatingPosture] = useState(false);
  const [pilotRun, setPilotRun] = useState<PilotRunState | null>(null);
  const [pilotAgentMode, setPilotAgentMode] = useState(false);
  const [pilotMaxSteps, setPilotMaxSteps] = useState(8);
  const [startingPilotRun, setStartingPilotRun] = useState(false);

  const switcherRef = useRef<HTMLDivElement>(null);
  const modelsReqSeqRef = useRef(0);
  const pilotRunRef = useRef<PilotRunState | null>(pilotRun);
  pilotRunRef.current = pilotRun;

  useEffect(() => {
    const eventsApi = api.on as unknown as PilotRunEventsExt | undefined;
    const unsub = eventsApi?.pilotStepUpdated?.((state) => {
      if (!isPilotRunState(state)) return;
      setPilotRun(state);
    });
    return () => {
      unsub?.();
    };
  }, [api]);

  const fetchOllamaModels = useCallback(async () => {
    const seq = ++modelsReqSeqRef.current;
    setLoadingModels(true);
    setModelsError(null);
    try {
      const res = await api.ai.listModels(settings.aiEndpoint?.trim() || undefined);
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
      if (modelsReqSeqRef.current === seq) setLoadingModels(false);
    }
  }, [api, settings.aiEndpoint, t]);

  useEffect(() => {
    if (!switcherOpen) return;
    if (provider === 'ollama') void fetchOllamaModels();
    const onMouseDown = (e: MouseEvent) => {
      if (switcherRef.current && !switcherRef.current.contains(e.target as Node)) {
        setSwitcherOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setSwitcherOpen(false);
    };
    document.addEventListener('mousedown', onMouseDown);
    document.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('mousedown', onMouseDown);
      document.removeEventListener('keydown', onKeyDown);
    };
  }, [switcherOpen, provider, fetchOllamaModels]);

  const handleSelectProvider = useCallback(
    async (nextProvider: AiProviderId) => {
      if (updatingModel) return;
      const preset = AI_PROVIDER_DEFAULTS[nextProvider];
      const patch: Partial<BrowserSettings> = { aiProvider: nextProvider };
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
          const isLocalEp = /^https?:\/\/(127\.0\.0\.1|localhost|\[::1\])(:\d+)?(\/|$)/i.test(currentEndpoint);
          if (isKnownDefaultEndpoint || !isLocalEp) patch.aiEndpoint = preset.endpoint;
        } else if (isKnownDefaultEndpoint) {
          patch.aiEndpoint = preset.endpoint;
        }
        if (isKnownDefaultModel && preset.model) patch.aiModel = preset.model;
      }
      setUpdatingModel(true);
      try {
        await api.settings.update(patch);
        if (nextProvider !== 'ollama') setSwitcherOpen(false);
      } catch {
        showToast(t('common.actionFailed'), 'error');
      } finally {
        setUpdatingModel(false);
      }
    },
    [api, settings.aiEndpoint, settings.aiModel, updatingModel, showToast, t]
  );

  const handleSelectModel = useCallback(
    async (nextModel: string, nextProvider?: string) => {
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
    },
    [api, updatingModel, showToast, t]
  );

  const handleTogglePosture = useCallback(
    async (nextPosture: 'assist' | 'pilot') => {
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
    },
    [api, activePosture, settings.featureCapabilitiesOverride, updatingPosture, showToast, t]
  );

  const handleTidyTabs = useCallback(async () => {
    if (tidyingTabs || typeof api.pilot?.tidyTabs !== 'function') return;
    setTidyingTabs(true);
    try {
      const res = await api.pilot.tidyTabs(activeWorkspace?.id);
      if (res.ok && res.groups.length > 0) {
        if (!res.applied) {
          for (const group of res.groups) {
            const created = await api.groups?.create(group.name, group.color, activeWorkspace?.id);
            if (created?.id) {
              await Promise.all(group.tabIds.map((tid) => api.tabs?.setGroup(tid, created.id)));
            }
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
  }, [api, activeWorkspace?.id, tidyingTabs, showToast, t]);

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
    if (memoryOpen) void loadMemories();
  }, [memoryOpen, loadMemories]);

  const handleSaveMemory = useCallback(
    async (fact: { id?: string; key: string; value: string; tags?: string[] }): Promise<boolean> => {
      const trimmedKey = fact.key.trim();
      const trimmedValue = fact.value.trim();
      if (!trimmedKey || !trimmedValue || typeof api.pilot?.memoryUpsert !== 'function') {
        return false;
      }
      setSavingMemory(true);
      try {
        const saved = await api.pilot.memoryUpsert({
          ...(fact.id ? { id: fact.id } : {}),
          key: trimmedKey,
          value: trimmedValue,
          tags: fact.tags ?? [],
          userVerified: true,
        });
        if (saved && saved.id) {
          setMemories((prev) => {
            const existingIdx = prev.findIndex((m) => m.id === saved.id || (fact.id && m.id === fact.id));
            if (existingIdx >= 0) {
              const next = [...prev];
              next[existingIdx] = saved;
              return next;
            }
            return [saved, ...prev];
          });
        } else {
          await loadMemories();
        }
        return true;
      } catch {
        showToast(t('common.actionFailed'), 'error');
        return false;
      } finally {
        setSavingMemory(false);
      }
    },
    [api, loadMemories, showToast, t]
  );

  const handleDeleteMemory = useCallback(
    async (id: string) => {
      if (typeof api.pilot?.memoryDelete !== 'function') return;
      try {
        if (await api.pilot.memoryDelete(id)) {
          setMemories((prev) => prev.filter((m) => m.id !== id));
        }
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [api, showToast, t]
  );

  const startPilotRun = useCallback(
    async (goal: string, tabId?: string | null): Promise<boolean> => {
      const trimmed = goal.trim();
      if (!trimmed || startingPilotRun) return false;
      const runStart = (api.pilot as unknown as PilotRunApiExt | undefined)?.runStart;
      if (typeof runStart !== 'function') {
        showToast(t('common.actionFailed'), 'error');
        return false;
      }
      setStartingPilotRun(true);
      try {
        const res = await runStart({
          goal: trimmed,
          tabId: tabId || undefined,
          maxSteps: pilotMaxSteps,
        });
        if (isPilotRunState(res)) {
          setPilotRun(res);
          return true;
        }
        if (res && typeof res === 'object') {
          if (res.ok === false) {
            showToast(res.error || t('common.actionFailed'), 'error');
            return false;
          }
          if (isPilotRunState(res.run)) {
            setPilotRun(res.run);
            return true;
          }
          return Boolean(res.ok);
        }
        return false;
      } catch (err) {
        showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
        return false;
      } finally {
        setStartingPilotRun(false);
      }
    },
    [api, pilotMaxSteps, startingPilotRun, showToast, t]
  );

  const cancelPilotRun = useCallback(async () => {
    const current = pilotRunRef.current;
    if (!current?.runId) return;
    const runCancel = (api.pilot as unknown as PilotRunApiExt | undefined)?.runCancel;
    if (typeof runCancel !== 'function') return;
    try {
      const res = await runCancel(current.runId);
      if (isPilotRunState(res)) {
        setPilotRun(res);
        return;
      }
      if (res && typeof res === 'object') {
        if (res.ok === false) {
          showToast(res.error || t('common.actionFailed'), 'error');
          return;
        }
        if (isPilotRunState(res.run)) {
          setPilotRun(res.run);
          return;
        }
        if (res.ok === true) {
          setPilotRun((prev) =>
            prev && prev.runId === current.runId && isPilotRunActive(prev.status)
              ? { ...prev, status: 'cancelled' }
              : prev
          );
        }
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  }, [api, showToast, t]);

  const dismissPilotRun = useCallback(() => {
    setPilotRun(null);
  }, []);

  return {
    switcherRef,
    switcherOpen,
    setSwitcherOpen,
    ollamaModels,
    loadingModels,
    modelsError,
    updatingModel,
    tidyingTabs,
    memoryOpen,
    setMemoryOpen,
    memories,
    loadingMemories,
    savingMemory,
    updatingPosture,
    pilotRun,
    pilotAgentMode,
    setPilotAgentMode,
    pilotMaxSteps,
    setPilotMaxSteps,
    startingPilotRun,
    fetchOllamaModels,
    handleSelectProvider,
    handleSelectModel,
    handleTogglePosture,
    handleTidyTabs,
    handleSaveMemory,
    handleDeleteMemory,
    startPilotRun,
    cancelPilotRun,
    dismissPilotRun,
  };
}
