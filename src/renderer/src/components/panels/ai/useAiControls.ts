import { useCallback, useEffect, useRef, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type {
  AiPosture,
  BrowserSettings,
  MemoryFact,
  PilotRunState,
  Workspace,
} from '@shared/types';
import { useLatestRef } from '../../../hooks/useLatestRef';
import { AI_PROVIDER_DEFAULTS, isLocalAiEndpoint } from '../../../utils/aiDefaults';
import { fireAndForgetIpc } from '../../../utils/ipcHelpers';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import type { AiProviderId } from './AiModelSwitcher';
import { isPilotRunActive } from './PilotRunTimeline';

function isPilotRunState(value: unknown): value is PilotRunState {
  if (!value || typeof value !== 'object') return false;
  const candidate = value as Record<string, unknown>;
  return (
    typeof candidate.runId === 'string' &&
    typeof candidate.status === 'string' &&
    Array.isArray(candidate.steps)
  );
}

interface UseAiControlsOptions {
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
  const memoriesReqSeqRef = useRef(0);
  const mountedRef = useRef(true);
  const pilotRunRef = useLatestRef(pilotRun);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    const unsub = api.on.pilotStepUpdated?.((state) => {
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
      if (!mountedRef.current || modelsReqSeqRef.current !== seq) return;
      if (res.ok) {
        setOllamaModels(res.models ?? []);
      } else {
        setOllamaModels([]);
        setModelsError(res.error || t('ai.connectionFailed'));
      }
    } catch (err) {
      if (!mountedRef.current || modelsReqSeqRef.current !== seq) return;
      setOllamaModels([]);
      setModelsError(err instanceof Error ? err.message : t('ai.connectionFailed'));
    } finally {
      if (mountedRef.current && modelsReqSeqRef.current === seq) setLoadingModels(false);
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
          if (isKnownDefaultEndpoint || !isLocalAiEndpoint(currentEndpoint)) {
            patch.aiEndpoint = preset.endpoint;
          }
        } else if (isKnownDefaultEndpoint) {
          patch.aiEndpoint = preset.endpoint;
        }
        if (isKnownDefaultModel && preset.model) patch.aiModel = preset.model;
      }
      setUpdatingModel(true);
      try {
        await api.settings.update(patch);
        if (mountedRef.current && nextProvider !== 'ollama') setSwitcherOpen(false);
      } catch {
        if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
      } finally {
        if (mountedRef.current) setUpdatingModel(false);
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
        if (mountedRef.current) setSwitcherOpen(false);
      } catch {
        if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
      } finally {
        if (mountedRef.current) setUpdatingModel(false);
      }
    },
    [api, updatingModel, showToast, t]
  );

  const handleTogglePosture = useCallback(
    async (nextPosture: 'assist' | 'pilot') => {
      if (updatingPosture || nextPosture === activePosture) return;
      const prevPosture = activePosture;
      let postureChanged = false;
      setUpdatingPosture(true);
      try {
        await api.pilot?.setPosture(nextPosture);
        postureChanged = true;
        await api.settings.update({
          aiPosture: nextPosture,
          featureCapabilitiesOverride: {
            ...(settings.featureCapabilitiesOverride ?? {}),
            aiPosture: nextPosture,
          },
        });
      } catch {
        if (postureChanged) {
          fireAndForgetIpc(api.pilot?.setPosture(prevPosture), {
            label: 'useAiControls.rollbackPosture',
          });
        }
        if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
      } finally {
        if (mountedRef.current) setUpdatingPosture(false);
      }
    },
    [api, activePosture, settings.featureCapabilitiesOverride, updatingPosture, showToast, t]
  );

  const handleTidyTabs = useCallback(async () => {
    if (tidyingTabs || typeof api.pilot?.tidyTabs !== 'function') return;
    setTidyingTabs(true);
    try {
      const res = await api.pilot.tidyTabs(activeWorkspace?.id);
      if (!mountedRef.current) return;
      if (res.ok && res.groups.length > 0) {
        if (!res.applied) {
          for (const group of res.groups) {
            const created = await api.groups?.create(group.name, group.color, activeWorkspace?.id);
            if (created?.id) {
              await Promise.all(group.tabIds.map((tid) => api.tabs?.setGroup(tid, created.id)));
            }
          }
        }
        if (mountedRef.current) showToast(`${t('pilot.tidyTabs')}: ${res.groups.length}`, 'success');
      } else if (!res.ok) {
        showToast(res.error || t('common.actionFailed'), 'error');
      } else {
        showToast(t('pilot.tidyTabs'), 'info');
      }
    } catch {
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    } finally {
      if (mountedRef.current) setTidyingTabs(false);
    }
  }, [api, activeWorkspace?.id, tidyingTabs, showToast, t]);

  const loadMemories = useCallback(async () => {
    if (typeof api.pilot?.memoryList !== 'function') return;
    const seq = ++memoriesReqSeqRef.current;
    setLoadingMemories(true);
    try {
      const list = await api.pilot.memoryList();
      if (!mountedRef.current || memoriesReqSeqRef.current !== seq) return;
      setMemories(Array.isArray(list) ? list : []);
    } catch (err) {
      logIgnoredError('useAiControls.loadMemories', err);
      if (!mountedRef.current || memoriesReqSeqRef.current !== seq) return;
      setMemories([]);
      showToast(t('common.actionFailed'), 'error');
    } finally {
      if (mountedRef.current && memoriesReqSeqRef.current === seq) setLoadingMemories(false);
    }
  }, [api, showToast, t]);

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
        if (!mountedRef.current) return true;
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
        if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
        return false;
      } finally {
        if (mountedRef.current) setSavingMemory(false);
      }
    },
    [api, loadMemories, showToast, t]
  );

  const handleDeleteMemory = useCallback(
    async (id: string) => {
      if (typeof api.pilot?.memoryDelete !== 'function') return;
      try {
        if ((await api.pilot.memoryDelete(id)) && mountedRef.current) {
          setMemories((prev) => prev.filter((m) => m.id !== id));
        }
      } catch {
        if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
      }
    },
    [api, showToast, t]
  );

  const startPilotRun = useCallback(
    async (goal: string, tabId?: string | null): Promise<boolean> => {
      const trimmed = goal.trim();
      if (!trimmed || startingPilotRun) return false;
      const runStart = api.pilot?.runStart;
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
        if (!mountedRef.current) return false;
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
        if (mountedRef.current) {
          showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
        }
        return false;
      } finally {
        if (mountedRef.current) setStartingPilotRun(false);
      }
    },
    [api, pilotMaxSteps, startingPilotRun, showToast, t]
  );

  const cancelPilotRun = useCallback(async () => {
    const current = pilotRunRef.current;
    if (!current?.runId) return;
    const runCancel = api.pilot?.runCancel;
    if (typeof runCancel !== 'function') return;
    try {
      const res = await runCancel(current.runId);
      if (!mountedRef.current) return;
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
      if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
    }
  }, [api, showToast, t]);

  const dismissPilotRun = useCallback(() => {
    setPilotRun(null);
  }, []);

  const rehydratePilotRun = useCallback((state: PilotRunState) => {
    if (!isPilotRunState(state)) return;
    setPilotRun((prev) => prev ?? state);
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
    rehydratePilotRun,
  };
}
