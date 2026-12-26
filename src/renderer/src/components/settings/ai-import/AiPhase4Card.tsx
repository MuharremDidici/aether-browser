import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ShieldOff } from 'lucide-react';
import type { ScheduledPilotTask, VoiceSessionState } from '@shared/types';
import { useLatestRef } from '../../../hooks/useLatestRef';
import {
  useApi,
  useCapabilities,
  useSettingsCore,
  useToast,
  useWorkspaceSummary,
} from '../../../store/useBrowserStore';
import { createTl, useI18n } from '../../../i18n';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import { SettingCard } from '../SettingsPrimitives';
import { AiRagSubsection } from './phase4/AiRagSubsection';
import { AiScheduledTasksSubsection } from './phase4/AiScheduledTasksSubsection';
import { AiVoiceSubsection } from './phase4/AiVoiceSubsection';
import { SHIELD_BADGE_CLS, VOICE_MODEL_OPTIONS } from './phase4/phase4Constants';

export const AiPhase4Card: React.FC<{ compact: boolean }> = ({ compact }) => {
  const api = useApi();
  const capabilities = useCapabilities();
  const { settings } = useSettingsCore();
  const { workspaces, activeWorkspaceId } = useWorkspaceSummary();
  const { showToast } = useToast();
  const { t } = useI18n();
  const tl = useMemo(() => createTl(t), [t]);
  const tlRef = useLatestRef(tl);

  const isPure = settings.aiPosture === 'pure';
  const eligibleWorkspaces = useMemo(
    () => workspaces.filter((ws) => !ws.isPrivate && !ws.strictIsolation),
    [workspaces]
  );
  const defaultWorkspaceId = useMemo(
    () =>
      eligibleWorkspaces.find((ws) => ws.id === activeWorkspaceId)?.id ??
      eligibleWorkspaces[0]?.id ??
      'ws-default',
    [eligibleWorkspaces, activeWorkspaceId]
  );

  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  // Local Voice (Whisper) shared state hydrated on mount and event pushes
  const [voiceState, setVoiceState] = useState<VoiceSessionState | null>(null);
  const [voiceModelId, setVoiceModelId] = useState<string>('ggml-base.en.bin');
  const [voiceTranscript, setVoiceTranscript] = useState('');
  const [voiceError, setVoiceError] = useState<string | null>(null);

  // Bounded Scheduled Tasks shared state hydrated on mount and event pushes
  const [tasks, setTasks] = useState<ScheduledPilotTask[]>([]);
  const [loadingTasks, setLoadingTasks] = useState(false);
  const [checkpointBanner, setCheckpointBanner] = useState<{
    taskName: string;
    reason: string;
  } | null>(null);
  const [dismissedCheckpointKey, setDismissedCheckpointKey] = useState<string | null>(null);
  const [taskSkillId, setTaskSkillId] = useState('');
  const [skillSuggestions, setSkillSuggestions] = useState<string[]>([]);

  const loadVoiceStatus = useCallback(async () => {
    if (isPure || typeof api.voice?.status !== 'function') return;
    try {
      const res = await api.voice.status();
      if (!mountedRef.current) return;
      if (res?.ok && res.state) {
        setVoiceState(res.state);
        if (VOICE_MODEL_OPTIONS.some((m) => m.id === res.state!.modelId)) {
          setVoiceModelId(res.state.modelId);
        }
        if (res.state.lastTranscript) setVoiceTranscript(res.state.lastTranscript);
        setVoiceError(res.state.error ?? null);
      }
    } catch (err) {
      logIgnoredError('AiPhase4Card.loadVoiceStatus', err);
    }
  }, [isPure, api]);

  const loadTasks = useCallback(async () => {
    if (isPure || typeof api.pilot?.tasksList !== 'function') return;
    setLoadingTasks(true);
    try {
      const res = await api.pilot.tasksList();
      if (mountedRef.current && res?.ok && Array.isArray(res.tasks)) setTasks(res.tasks);
    } catch (err) {
      logIgnoredError('AiPhase4Card.loadTasks', err);
    } finally {
      if (mountedRef.current) setLoadingTasks(false);
    }
  }, [isPure, api]);

  useEffect(() => {
    if (isPure) return;
    let active = true;
    void loadVoiceStatus();
    void loadTasks();
    if (typeof api.pilot?.skillsList === 'function') {
      void api.pilot
        .skillsList()
        .then((res) => {
          if (!active || !mountedRef.current) return;
          const list = Array.isArray(res) ? res : (res?.skills ?? []);
          if (Array.isArray(list)) {
            setSkillSuggestions(list.map((s) => s.id));
            setTaskSkillId((prev) => prev || list[0]?.id || '');
          }
        })
        .catch((err) => logIgnoredError('AiPhase4Card.skillsList', err));
    }
    return () => {
      active = false;
    };
  }, [isPure, loadVoiceStatus, loadTasks, api]);

  useEffect(() => {
    if (isPure) return;
    const unsubVoice = api.on?.voiceTranscript?.((payload) => {
      if (!mountedRef.current || !payload || typeof payload.text !== 'string') return;
      const snippet = payload.text.trim();
      if (snippet) setVoiceTranscript(snippet);
      if (payload.final) {
        setVoiceState((prev) => (prev ? { ...prev, capturing: false, lastTranscript: snippet } : prev));
      }
    });
    const unsubTasks = api.on?.pilotTaskEvent?.((payload) => {
      if (!mountedRef.current || !payload || typeof payload !== 'object') return;
      if (Array.isArray(payload.tasks)) setTasks(payload.tasks);
      if (
        payload.task?.lastRunStatus === 'paused-checkpoint' ||
        payload.event.toLowerCase().includes('checkpoint')
      ) {
        const currentTl = tlRef.current;
        setDismissedCheckpointKey(null);
        setCheckpointBanner({
          taskName: payload.task?.name || currentTl('tasks.defaultTaskName', 'Scheduled task'),
          reason:
            payload.reason ||
            payload.task?.pendingCheckpointReason ||
            currentTl(
              'tasks.checkpointDefaultReason',
              'Headless Tier 2/3 action paused pending user approval.'
            ),
        });
      }
    });
    return () => {
      unsubVoice?.();
      unsubTasks?.();
    };
  }, [isPure, api, tlRef]);

  if (isPure) {
    return (
      <SettingCard
        title={tl('rag.phase4Title', 'Local RAG, Voice & Scheduled Tasks')}
        badge={
          <span className="aether-badge bg-tonal-tile border border-chrome text-chrome-muted">
            <ShieldOff aria-hidden="true" className="w-3 h-3" />
            <span>{tl('rag.pureDormantBadge', 'Dormant')}</span>
          </span>
        }
      >
        <div
          data-testid="ai-phase4-pure-notice"
          className="flex items-start gap-2.5 p-3 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-caption text-chrome-secondary leading-relaxed"
        >
          <ShieldOff aria-hidden="true" className="w-4 h-4 text-chrome-muted shrink-0 mt-0.5" />
          <p>
            {tl(
              'rag.pureDormantNotice',
              'In Pure mode, Local Hybrid RAG, Local Voice (Whisper), and Scheduled Tasks remain completely dormant — zero RAM, zero background threads, and zero microphone handles.'
            )}
          </p>
        </div>
      </SettingCard>
    );
  }

  return (
    <SettingCard
      title={tl('rag.phase4Title', 'Local RAG, Voice & Scheduled Tasks')}
      badge={
        capabilities.workCanvasEnabled ? (
          <span className={SHIELD_BADGE_CLS}>
            <span>{t('aiPhase4.workCanvasBadge')}</span>
          </span>
        ) : undefined
      }
    >
      <div className="space-y-5">
        <AiRagSubsection api={api} mountedRef={mountedRef} showToast={showToast} tl={tl} />
        <hr className="border-chrome" />
        <AiVoiceSubsection
          api={api}
          mountedRef={mountedRef}
          voiceState={voiceState}
          setVoiceState={setVoiceState}
          voiceModelId={voiceModelId}
          setVoiceModelId={setVoiceModelId}
          voiceTranscript={voiceTranscript}
          setVoiceTranscript={setVoiceTranscript}
          voiceError={voiceError}
          setVoiceError={setVoiceError}
          showToast={showToast}
          tl={tl}
        />
        <hr className="border-chrome" />
        <AiScheduledTasksSubsection
          api={api}
          compact={compact}
          mountedRef={mountedRef}
          tasks={tasks}
          setTasks={setTasks}
          loadingTasks={loadingTasks}
          skillSuggestions={skillSuggestions}
          taskSkillId={taskSkillId}
          setTaskSkillId={setTaskSkillId}
          eligibleWorkspaces={eligibleWorkspaces}
          defaultWorkspaceId={defaultWorkspaceId}
          checkpointBanner={checkpointBanner}
          setCheckpointBanner={setCheckpointBanner}
          dismissedCheckpointKey={dismissedCheckpointKey}
          setDismissedCheckpointKey={setDismissedCheckpointKey}
          closeLabel={t('common.close')}
          showToast={showToast}
          tl={tl}
        />
      </div>
    </SettingCard>
  );
};
