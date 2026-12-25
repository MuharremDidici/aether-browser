import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle, Clock, Database, Download, ExternalLink, Loader2,
  Mic, MicOff, Pause, Play, Plus, RefreshCw, Search, Shield, ShieldOff, Trash2, Upload, X,
} from 'lucide-react';
import type {
  RagQueryResult, ScheduledPilotTask,
  ScheduledTaskStatus, VoiceSessionState,
} from '@shared/types';
import { useApi, useCapabilities, useSettingsCore, useToast, useWorkspaceSummary } from '../../../store/useBrowserStore';
import { createTl, useI18n } from '../../../i18n';
import { getHostname } from '../../../utils/format';
import { fireAndForgetIpc } from '../../../utils/ipcHelpers';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import { isSafeHttpUrl } from '../../../utils/navigation';
import { SettingCard } from '../SettingsPrimitives';

const VOICE_MODEL_OPTIONS = [
  { id: 'ggml-tiny.bin', langType: 'multilingual' },
  { id: 'ggml-tiny.en.bin', langType: 'english' },
  { id: 'ggml-base.bin', langType: 'multilingual' },
  { id: 'ggml-base.en.bin', langType: 'english' },
  { id: 'ggml-small.bin', langType: 'multilingual' },
  { id: 'ggml-small.en.bin', langType: 'english' },
] as const;

const TASK_STATUS_STYLE: Record<ScheduledTaskStatus, [string, string, string]> = {
  running: ['tasks.statusRunning', 'Running', 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'],
  'paused-checkpoint': ['tasks.statusPausedCheckpoint', 'Checkpoint', 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] border border-[var(--aether-warning-border)]'],
  completed: ['tasks.statusCompleted', 'Completed', 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'],
  'budget-exhausted': ['tasks.statusBudgetExhausted', 'Budget Reached', 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] border border-[var(--aether-warning-border)]'],
  failed: ['tasks.statusFailed', 'Failed', 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] border border-[var(--aether-danger-border)]'],
  paused: ['tasks.statusPaused', 'Paused', 'bg-tonal-tile text-chrome-muted border border-[var(--aether-border)]'],
  idle: ['tasks.statusIdle', 'Idle', 'bg-tonal-tile text-chrome-secondary border border-[var(--aether-border)]'],
};

const MAX_WAV_BYTES = 10 * 1024 * 1024;

function arrayBufferToBase64(buffer: ArrayBuffer): string {
  const bytes = new Uint8Array(buffer);
  const chunkSize = 0x8000;
  const parts: string[] = [];
  for (let i = 0; i < bytes.length; i += chunkSize) {
    parts.push(String.fromCharCode(...bytes.subarray(i, i + chunkSize)));
  }
  return btoa(parts.join(''));
}

const INPUT_CLS = 'aether-input w-full px-2.5 py-1.5 text-caption';
const SHIELD_BADGE_CLS =
  'aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]';

export const AiPhase4Card: React.FC<{ compact: boolean }> = ({ compact }) => {
  const api = useApi();
  const capabilities = useCapabilities();
  const { settings } = useSettingsCore();
  const { workspaces, activeWorkspaceId } = useWorkspaceSummary();
  const { showToast } = useToast();
  const { t } = useI18n();
  const tl = useMemo(() => createTl(t), [t]);

  const isPure = settings.aiPosture === 'pure';
  const eligibleWorkspaces = useMemo(
    () => workspaces.filter((ws) => !ws.isPrivate && !ws.strictIsolation),
    [workspaces]
  );
  const defaultWorkspaceId = useMemo(
    () => eligibleWorkspaces.find((ws) => ws.id === activeWorkspaceId)?.id ?? eligibleWorkspaces[0]?.id ?? 'ws-default',
    [eligibleWorkspaces, activeWorkspaceId]
  );

  // Local Hybrid RAG
  const [ragQuery, setRagQuery] = useState('');
  const [ragResults, setRagResults] = useState<RagQueryResult[]>([]);
  const [ragIndexedCount, setRagIndexedCount] = useState<number | null>(null);
  const [ragSkippedCount, setRagSkippedCount] = useState<number | null>(null);
  const [ragBusy, setRagBusy] = useState<'idle' | 'reindex' | 'search' | 'clear'>('idle');
  const [confirmClearRag, setConfirmClearRag] = useState(false);

  // Local Voice (Whisper)
  const [voiceState, setVoiceState] = useState<VoiceSessionState | null>(null);
  const [voiceModelId, setVoiceModelId] = useState<string>('ggml-base.en.bin');
  const [voiceTranscript, setVoiceTranscript] = useState('');
  const [voiceError, setVoiceError] = useState<string | null>(null);
  const [voiceBusy, setVoiceBusy] = useState<'idle' | 'download' | 'transcribe' | 'stop'>('idle');
  const wavInputRef = useRef<HTMLInputElement>(null);

  // Bounded Scheduled Tasks
  const [tasks, setTasks] = useState<ScheduledPilotTask[]>([]);
  const [loadingTasks, setLoadingTasks] = useState(false);
  const [confirmDeleteTaskId, setConfirmDeleteTaskId] = useState<string | null>(null);
  const [checkpointBanner, setCheckpointBanner] = useState<{ taskName: string; reason: string } | null>(null);
  const [dismissedCheckpointKey, setDismissedCheckpointKey] = useState<string | null>(null);
  const [taskBusyId, setTaskBusyId] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const taskBusyRef = useRef<string | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
  const [showAddTask, setShowAddTask] = useState(false);
  const [taskName, setTaskName] = useState('');
  const [taskSkillId, setTaskSkillId] = useState('');
  const [taskScheduleExpr, setTaskScheduleExpr] = useState('every:60m');
  const [taskWorkspaceId, setTaskWorkspaceId] = useState(defaultWorkspaceId);
  const [taskMaxSteps, setTaskMaxSteps] = useState(6);
  const [taskMaxDurationSecs, setTaskMaxDurationSecs] = useState(90);
  const [taskAllowedOrigins, setTaskAllowedOrigins] = useState('');
  const [taskFormError, setTaskFormError] = useState<string | null>(null);
  const [savingTask, setSavingTask] = useState(false);
  const [skillSuggestions, setSkillSuggestions] = useState<string[]>([]);

  useEffect(() => {
    setTaskWorkspaceId((prev) => (eligibleWorkspaces.some((ws) => ws.id === prev) ? prev : defaultWorkspaceId));
  }, [eligibleWorkspaces, defaultWorkspaceId]);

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
      void api.pilot.skillsList().then((res) => {
        if (!active) return;
        const list = Array.isArray(res) ? res : (res?.skills ?? []);
        if (Array.isArray(list)) {
          setSkillSuggestions(list.map((s) => s.id));
          setTaskSkillId((prev) => prev || list[0]?.id || '');
        }
      }).catch((err) => logIgnoredError('AiPhase4Card.skillsList', err));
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
      if (payload.final) setVoiceState((prev) => (prev ? { ...prev, capturing: false, lastTranscript: snippet } : prev));
    });
    const unsubTasks = api.on?.pilotTaskEvent?.((payload) => {
      if (!mountedRef.current || !payload || typeof payload !== 'object') return;
      if (Array.isArray(payload.tasks)) setTasks(payload.tasks);
      if (payload.task?.lastRunStatus === 'paused-checkpoint' || payload.event.toLowerCase().includes('checkpoint')) {
        setDismissedCheckpointKey(null);
        setCheckpointBanner({
          taskName: payload.task?.name || tl('tasks.defaultTaskName', 'Scheduled task'),
          reason:
            payload.reason ||
            payload.task?.pendingCheckpointReason ||
            tl('tasks.checkpointDefaultReason', 'Headless Tier 2/3 action paused pending user approval.'),
        });
      }
    });
    return () => { unsubVoice?.(); unsubTasks?.(); };
  }, [isPure, api, tl]);

  if (isPure) {
    return (
      <SettingCard
        title={tl('rag.phase4Title', 'Local RAG, Voice & Scheduled Tasks')}
        badge={
          <span className="aether-badge bg-tonal-tile border border-[var(--aether-border)] text-chrome-muted">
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
            {tl('rag.pureDormantNotice', 'In Pure mode, Local Hybrid RAG, Local Voice (Whisper), and Scheduled Tasks remain completely dormant — zero RAM, zero background threads, and zero microphone handles.')}
          </p>
        </div>
      </SettingCard>
    );
  }

  const handleOpenCitation = (url: string) => {
    const safeUrl = isSafeHttpUrl(url);
    if (!safeUrl) { showToast(tl('rag.invalidCitationUrl', 'Blocked unsafe citation URL.'), 'error'); return; }
    fireAndForgetIpc(api.tabs.create({ url: safeUrl, activate: true }), {
      label: 'AiPhase4Card.openCitation',
      notify: showToast,
      errorMessage: tl('common.actionFailed', 'Action failed'),
    });
  };

  const handleRagReindex = async () => {
    if (ragBusy !== 'idle') return;
    if (typeof api.rag?.reindex !== 'function') { showToast(tl('rag.unavailable', 'Local Hybrid RAG backend is unavailable.'), 'error'); return; }
    setRagBusy('reindex');
    try {
      const res = await api.rag.reindex();
      if (!res?.ok) { showToast(res?.error || tl('rag.reindexFailed', 'RAG reindex failed.'), 'error'); return; }
      setRagIndexedCount(typeof res.indexedCount === 'number' ? res.indexedCount : null);
      setRagSkippedCount(typeof res.skippedPrivateCount === 'number' ? res.skippedPrivateCount : null);
      showToast(tl('rag.reindexDone', 'Local RAG index updated.'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tl('rag.reindexFailed', 'RAG reindex failed.'), 'error');
    } finally { setRagBusy('idle'); }
  };

  const handleRagClear = async () => {
    if (ragBusy !== 'idle') return;
    if (typeof api.rag?.clear !== 'function') { showToast(tl('rag.unavailable', 'Local Hybrid RAG backend is unavailable.'), 'error'); return; }
    setRagBusy('clear');
    setConfirmClearRag(false);
    try {
      const res = await api.rag.clear();
      if (!res?.ok) { showToast(res?.error || tl('rag.clearFailed', 'Failed to clear RAG index.'), 'error'); return; }
      setRagResults([]);
      setRagIndexedCount(0);
      setRagSkippedCount(null);
      showToast(tl('rag.cleared', 'Local RAG index cleared.'), 'info');
    } catch { showToast(tl('rag.clearFailed', 'Failed to clear RAG index.'), 'error'); } finally { setRagBusy('idle'); }
  };

  const handleRagSearch = async (e: React.FormEvent) => {
    e.preventDefault();
    const q = ragQuery.trim();
    if (!q || ragBusy !== 'idle') return;
    if (typeof api.rag?.search !== 'function') { showToast(tl('rag.unavailable', 'Local Hybrid RAG backend is unavailable.'), 'error'); return; }
    setRagBusy('search');
    try {
      const res = await api.rag.search({ query: q, limit: 5 });
      if (!res?.ok) { showToast(res?.error || tl('rag.searchFailed', 'Local RAG search failed.'), 'error'); return; }
      setRagResults(Array.isArray(res.results) ? res.results : []);
      if (typeof res.indexedCount === 'number') setRagIndexedCount(res.indexedCount);
    } catch { showToast(tl('rag.searchFailed', 'Local RAG search failed.'), 'error'); } finally { setRagBusy('idle'); }
  };

  const handleVoiceDownload = async () => {
    if (voiceBusy !== 'idle') return;
    if (typeof api.voice?.modelDownload !== 'function') {
      const msg = tl('voice.unavailable', 'Local Whisper voice backend is unavailable.');
      setVoiceError(msg); showToast(msg, 'error'); return;
    }
    setVoiceBusy('download'); setVoiceError(null);
    try {
      const res = await api.voice.modelDownload({ modelId: voiceModelId });
      if (res?.state) setVoiceState(res.state);
      if (!res?.ok) {
        const msg = res?.error || tl('voice.downloadFailed', 'Failed to download local model.');
        setVoiceError(msg); showToast(msg, 'error'); return;
      }
      showToast(tl('voice.downloadDone', 'Local Whisper model ready.'), 'success');
    } catch (err) {
      const msg = err instanceof Error ? err.message : tl('voice.downloadFailed', 'Failed to download local model.');
      setVoiceError(msg); showToast(msg, 'error');
    } finally { setVoiceBusy('idle'); }
  };

  const handleVoiceWavSelected = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file || voiceBusy !== 'idle') return;
    if (file.size > MAX_WAV_BYTES) {
      const msg = tl('voice.wavReadFailed', 'Could not read the selected WAV file (max 10 MB).');
      setVoiceError(msg);
      showToast(msg, 'error');
      return;
    }
    if (typeof api.voice?.start !== 'function') {
      const msg = tl('voice.unavailable', 'Local Whisper voice backend is unavailable.');
      setVoiceError(msg);
      showToast(msg, 'error');
      return;
    }
    setVoiceBusy('transcribe');
    setVoiceError(null);
    try {
      const buf = await file.arrayBuffer();
      const audioWavBase64 = arrayBufferToBase64(buf);
      const res = await api.voice.start({ modelId: voiceModelId, audioWavBase64 });
      if (res?.state) setVoiceState(res.state);
      if (!res?.ok) {
        const msg = res?.error || tl('voice.startFailed', 'Local voice dictation could not start.');
        setVoiceError(msg);
        showToast(msg, 'error');
      } else if (res.state?.lastTranscript) {
        setVoiceTranscript(res.state.lastTranscript);
      }
    } catch (err) {
      const msg =
        err instanceof Error
          ? err.message
          : tl('voice.wavReadFailed', 'Could not read the selected WAV file.');
      setVoiceError(msg);
      showToast(msg, 'error');
    } finally {
      setVoiceBusy('idle');
    }
  };

  const handleVoiceStop = async () => {
    if (voiceBusy !== 'idle' || typeof api.voice?.stop !== 'function') return;
    setVoiceBusy('stop');
    setVoiceError(null);
    try {
      const res = await api.voice.stop();
      if (res?.state) setVoiceState(res.state);
    } catch (err) {
      const msg = err instanceof Error ? err.message : tl('voice.startFailed', 'Local voice dictation could not start.');
      setVoiceError(msg);
      showToast(msg, 'error');
    } finally {
      setVoiceBusy('idle');
    }
  };

  const handleTaskPauseToggle = async (task: ScheduledPilotTask) => {
    if (taskBusyRef.current) return;
    if (typeof api.pilot?.tasksPause !== 'function') { showToast(tl('tasks.unavailable', 'Scheduled Tasks backend is unavailable.'), 'error'); return; }
    const nextPaused = task.lastRunStatus !== 'paused' && task.enabled;
    taskBusyRef.current = task.id;
    setTaskBusyId(task.id);
    try {
      const res = await api.pilot.tasksPause({ id: task.id, paused: nextPaused });
      if (!mountedRef.current) return;
      if (!res?.ok) { showToast(res?.error || tl('tasks.updateFailed', 'Failed to update task.'), 'error'); return; }
      if (Array.isArray(res.tasks)) setTasks(res.tasks);
      else if (res.task) setTasks((prev) => prev.map((item) => (item.id === res.task!.id ? res.task! : item)));
    } catch (err) {
      logIgnoredError('AiPhase4Card.taskPause', err);
      if (mountedRef.current) showToast(tl('tasks.updateFailed', 'Failed to update task.'), 'error');
    } finally {
      taskBusyRef.current = null;
      if (mountedRef.current) setTaskBusyId(null);
    }
  };

  const handleTaskDelete = async (id: string) => {
    if (taskBusyRef.current) return;
    if (typeof api.pilot?.tasksDelete !== 'function') { showToast(tl('tasks.unavailable', 'Scheduled Tasks backend is unavailable.'), 'error'); return; }
    taskBusyRef.current = id;
    setTaskBusyId(id);
    try {
      const res = await api.pilot.tasksDelete(id);
      if (!mountedRef.current) return;
      if (!res?.ok) { showToast(res?.error || tl('tasks.deleteFailed', 'Failed to delete task.'), 'error'); return; }
      if (Array.isArray(res.tasks)) setTasks(res.tasks);
      else setTasks((prev) => prev.filter((item) => item.id !== id));
      setConfirmDeleteTaskId(null);
      setCheckpointBanner(null);
      showToast(tl('tasks.deleted', 'Scheduled task deleted.'), 'info');
    } catch (err) {
      logIgnoredError('AiPhase4Card.taskDelete', err);
      if (mountedRef.current) showToast(tl('tasks.deleteFailed', 'Failed to delete task.'), 'error');
    } finally {
      taskBusyRef.current = null;
      if (mountedRef.current) setTaskBusyId(null);
    }
  };

  const handleTaskSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (savingTask) return;
    const name = taskName.trim();
    const skillId = taskSkillId.trim();
    const scheduleExpr = taskScheduleExpr.trim();
    const steps = Math.trunc(taskMaxSteps);
    const duration = Math.trunc(taskMaxDurationSecs);
    const origins = taskAllowedOrigins.split(',').map((s) => s.trim()).filter(Boolean);

    if (!name) { setTaskFormError(tl('tasks.validationName', 'Task name is required.')); return; }
    if (!skillId) { setTaskFormError(tl('tasks.validationSkill', 'Skill ID is required.')); return; }
    if (!scheduleExpr) { setTaskFormError(tl('tasks.validationSchedule', 'Schedule expression is required.')); return; }
    if (!Number.isFinite(steps) || steps < 1 || steps > 12) { setTaskFormError(tl('tasks.validationSteps', 'Max steps must be between 1 and 12.')); return; }
    if (!Number.isFinite(duration) || duration < 10 || duration > 300) { setTaskFormError(tl('tasks.validationDuration', 'Max duration must be between 10 and 300 seconds.')); return; }
    if (typeof api.pilot?.tasksUpsert !== 'function') { setTaskFormError(tl('tasks.unavailable', 'Scheduled Tasks backend is unavailable.')); return; }

    setTaskFormError(null); setSavingTask(true);
    try {
      const res = await api.pilot.tasksUpsert({
        name, skillId, scheduleExpr, workspaceId: taskWorkspaceId || defaultWorkspaceId,
        maxSteps: steps, maxDurationSecs: duration, allowedOrigins: origins, enabled: true,
      });
      if (!res?.ok) { setTaskFormError(res?.error || tl('tasks.saveFailed', 'Failed to save scheduled task.')); return; }
      if (Array.isArray(res.tasks)) setTasks(res.tasks);
      else if (res.task) setTasks((prev) => [...prev, res.task!]);
      setTaskName(''); setTaskAllowedOrigins(''); setShowAddTask(false);
      showToast(tl('tasks.saved', 'Scheduled task saved.'), 'success');
    } catch (err) {
      setTaskFormError(err instanceof Error ? err.message : tl('tasks.saveFailed', 'Failed to save scheduled task.'));
    } finally { setSavingTask(false); }
  };

  const checkpointTasks = tasks.filter((item) => item.lastRunStatus === 'paused-checkpoint');
  const activeCheckpointKey = checkpointBanner
    ? `${checkpointBanner.taskName}:${checkpointBanner.reason}`
    : checkpointTasks[0]
      ? `${checkpointTasks[0].id}:${checkpointTasks[0].pendingCheckpointReason ?? ''}`
      : null;
  const showCheckpointBanner =
    activeCheckpointKey !== null && activeCheckpointKey !== dismissedCheckpointKey;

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
        {/* 1. Local Hybrid RAG */}
        <div className="space-y-2.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 flex-wrap">
              <Database aria-hidden="true" className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
              <span className="text-body font-semibold text-chrome">{tl('rag.sectionTitle', 'Local Hybrid RAG')}</span>
              <span className={SHIELD_BADGE_CLS}>
                <Shield aria-hidden="true" className="w-3 h-3 shrink-0" />
                <span>{tl('rag.privacyBadge', 'Private, Forgetful & Strict tabs excluded')}</span>
              </span>
            </div>
            <div className="flex items-center gap-1.5">
              <button type="button" disabled={ragBusy !== 'idle'} onClick={() => void handleRagReindex()} className="aether-btn-secondary px-2.5 py-1 text-caption">
                <RefreshCw aria-hidden="true" className={`w-3 h-3 ${ragBusy === 'reindex' ? 'animate-spin motion-reduce:animate-none' : ''}`} />
                <span>{tl('rag.reindexNow', 'Reindex Now')}</span>
              </button>
              {confirmClearRag ? (
                <div className="inline-flex items-center gap-1.5">
                  <span className="text-caption text-[var(--aether-danger-fg)] font-medium">
                    {tl('aiPhase4.clearRagConfirm', 'Clear local RAG index?')}
                  </span>
                  <button
                    type="button"
                    disabled={ragBusy !== 'idle'}
                    onClick={() => void handleRagClear()}
                    aria-label={tl('aiPhase4.clearRagConfirm', 'Clear local RAG index?')}
                    className="aether-btn-danger px-2.5 py-1 text-caption"
                  >
                    {tl('common.clear', 'Clear')}
                  </button>
                  <button
                    type="button"
                    disabled={ragBusy !== 'idle'}
                    onClick={() => setConfirmClearRag(false)}
                    className="aether-btn-secondary px-2 py-1 text-caption"
                  >
                    {tl('common.cancel', 'Cancel')}
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  disabled={ragBusy !== 'idle'}
                  onClick={() => setConfirmClearRag(true)}
                  className="aether-btn-danger px-2.5 py-1 text-caption"
                >
                  <Trash2 aria-hidden="true" className="w-3 h-3" />
                  <span>{tl('rag.clearIndex', 'Clear Index')}</span>
                </button>
              )}
            </div>
          </div>

          {ragIndexedCount !== null && (
            <p className="text-micro font-mono tabular-nums text-chrome-muted">
              {tl('rag.indexedCountLabel', 'Indexed documents')}: {ragIndexedCount}
              {ragSkippedCount !== null && ragSkippedCount > 0 ? ` · ${tl('rag.skippedPrivateLabel', 'Excluded private')}: ${ragSkippedCount}` : ''}
            </p>
          )}

          <form onSubmit={(e) => void handleRagSearch(e)} className="flex items-center gap-1.5">
            <input type="text" value={ragQuery} onChange={(e) => setRagQuery(e.target.value)} placeholder={tl('rag.quickSearchPlaceholder', 'Quick search local bookmarks, history, notes…')} aria-label={tl('rag.quickSearchPlaceholder', 'Quick search local bookmarks, history, notes…')} className="aether-input flex-1 min-w-0 text-caption" />
            <button type="submit" disabled={!ragQuery.trim() || ragBusy !== 'idle'} className="aether-btn-primary px-3 py-1.5 text-caption shrink-0">
              {ragBusy === 'search' ? <Loader2 aria-hidden="true" className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" /> : <Search aria-hidden="true" className="w-3.5 h-3.5" />}
              <span>{tl('rag.searchBtn', 'Search')}</span>
            </button>
          </form>

          {ragResults.length > 0 && (
            <div className="space-y-1.5 pt-0.5">
              {ragResults.map((result) => {
                const safeUrl = isSafeHttpUrl(result.citation.url);
                return (
                  <div key={result.docId} className="flex items-center justify-between gap-2 px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-caption">
                    <div className="min-w-0 flex-1 space-y-0.5">
                      <div className="flex items-center gap-1.5 flex-wrap">
                        <span className="aether-badge bg-[var(--aether-tonal-surface)] text-chrome-muted font-mono uppercase">{result.kind}</span>
                        <span className="font-mono tabular-nums text-micro text-[var(--aether-tonal-teal)]">RRF {result.rrfScore.toFixed(3)}</span>
                        <span className="font-medium text-chrome truncate">{result.citation.title || getHostname(result.citation.url)}</span>
                      </div>
                      {result.citation.quote && <p className="text-caption text-chrome-muted truncate">{result.citation.quote}</p>}
                    </div>
                    {safeUrl && (
                      <button type="button" onClick={() => handleOpenCitation(result.citation.url)} className="inline-flex items-center gap-1 px-2 py-1 rounded-ae-md bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-teal-soft)] hover:text-[var(--aether-tonal-on-teal-soft)] text-caption font-medium shrink-0">
                        <ExternalLink aria-hidden="true" className="w-3 h-3" />
                        <span>{tl('rag.openCitation', 'Open')}</span>
                      </button>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </div>

        <hr className="border-[var(--aether-border)]" />

        {/* 2. Opt-in Local Voice (Whisper) */}
        <div className="space-y-2.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 flex-wrap">
              <Mic aria-hidden="true" className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)]" />
              <span className="text-body font-semibold text-chrome">{tl('voice.sectionTitle', 'Opt-in Local Voice (Whisper)')}</span>
              <span className={SHIELD_BADGE_CLS}>
                <Shield aria-hidden="true" className="w-3 h-3 shrink-0" />
                <span>{tl('voice.localOnlyBadge', 'Local-Only · Zero cloud audio upload')}</span>
              </span>
            </div>
            <div className="flex items-center gap-1.5 flex-wrap text-micro">
              <span className={`aether-badge ${voiceState?.modelInstalled ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]' : 'bg-tonal-tile text-chrome-muted border border-[var(--aether-border)]'}`}>
                {voiceState?.modelInstalled ? tl('voice.modelInstalled', 'Model installed') : tl('voice.modelMissing', 'Model missing')}
              </span>
              <span className={`aether-badge ${voiceState?.binaryAvailable ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]' : 'bg-tonal-tile text-chrome-muted border border-[var(--aether-border)]'}`}>
                {voiceState?.binaryAvailable ? tl('voice.binaryReady', 'Whisper ready') : tl('voice.binaryMissing', 'Binary missing')}
              </span>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <select aria-label={tl('voice.modelLabel', 'Whisper model')} value={voiceModelId} onChange={(e) => setVoiceModelId(e.target.value)} className="aether-input w-auto font-mono text-caption">
              {VOICE_MODEL_OPTIONS.map((m) => (
                <option key={m.id} value={m.id}>
                  {`${m.id} (${m.langType === 'multilingual' ? tl('aiPhase4.multilingual', 'Multilingual') : tl('aiPhase4.english', 'English')})`}
                </option>
              ))}
            </select>
            <button type="button" disabled={voiceBusy !== 'idle'} onClick={() => void handleVoiceDownload()} className="aether-btn-secondary">
              {voiceBusy === 'download' ? <Loader2 aria-hidden="true" className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" /> : <Download aria-hidden="true" className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />}
              <span>{tl('voice.downloadModel', 'Download Model')}</span>
            </button>
            <input
              ref={wavInputRef}
              type="file"
              accept=".wav,audio/wav"
              aria-label={tl('voice.pickWavFile', 'Transcribe Local WAV')}
              onChange={(e) => void handleVoiceWavSelected(e)}
              className="hidden"
            />
            <button
              type="button"
              disabled={voiceBusy !== 'idle'}
              onClick={() => wavInputRef.current?.click()}
              className="aether-btn-primary"
            >
              {voiceBusy === 'transcribe' ? (
                <Loader2 aria-hidden="true" className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
              ) : (
                <Upload aria-hidden="true" className="w-3.5 h-3.5" />
              )}
              <span>{tl('voice.pickWavFile', 'Transcribe Local WAV')}</span>
            </button>
            {voiceState?.capturing && (
              <button
                type="button"
                disabled={voiceBusy !== 'idle'}
                onClick={() => void handleVoiceStop()}
                className="aether-btn-danger"
              >
                <MicOff aria-hidden="true" className="w-3.5 h-3.5" />
                <span>{tl('voice.stopDictation', 'Stop Dictation')}</span>
              </button>
            )}
          </div>
          <p className="text-caption text-chrome-muted leading-snug">
            {tl('voice.wavOnlyHint', 'Choose a local .wav file (processed locally, zero cloud upload). Live microphone capture is not yet available.')}
          </p>

          {voiceError && <p role="alert" className="text-caption text-[var(--aether-danger-fg)]">{voiceError}</p>}
          {voiceTranscript && (
            <div className="px-3 py-2 rounded-ae-lg bg-tonal-tile border border-[var(--aether-border)] text-caption text-chrome-secondary">
              <span className="font-mono text-caption text-chrome-muted me-2">{tl('voice.transcriptPreview', 'Transcript')}:</span>
              <span>{voiceTranscript}</span>
            </div>
          )}
        </div>

        <hr className="border-[var(--aether-border)]" />

        {/* 3. Unified Policy & Bounded Scheduled Tasks */}
        <div className="space-y-2.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="space-y-1 min-w-0">
              <div className="flex items-center gap-2 flex-wrap">
                <Clock aria-hidden="true" className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
                <span className="text-body font-semibold text-chrome">{tl('tasks.sectionTitle', 'Unified Policy & Bounded Scheduled Tasks')}</span>
              </div>
              <span className="aether-badge bg-tonal-tile border border-[var(--aether-border)] text-chrome-secondary font-normal">
                <Shield aria-hidden="true" className="w-3 h-3 text-[var(--aether-tonal-teal)] shrink-0" />
                <span>{tl('tasks.unifiedPolicyBadge', 'Single policy engine governs Pilot, Skills, Scheduled Tasks & MCP; headless Tier 2/3 actions auto-pause for HITL checkpoint')}</span>
              </span>
            </div>
            <button type="button" onClick={() => setShowAddTask((v) => !v)} className="inline-flex items-center gap-1 px-2.5 py-1 rounded-ae-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-caption font-semibold hover:opacity-90 shrink-0">
              <Plus aria-hidden="true" className="w-3.5 h-3.5" />
              <span>{tl('tasks.addTask', 'Add Task')}</span>
            </button>
          </div>

          {showCheckpointBanner && (
            <div role="alert" data-testid="tasks-checkpoint-banner" className="flex items-start gap-2 px-3 py-2 rounded-ae-lg bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-caption text-[var(--aether-warning-fg)]">
              <AlertTriangle aria-hidden="true" className="w-4 h-4 shrink-0 mt-0.5" />
              <div className="min-w-0 flex-1 space-y-0.5">
                <div className="font-semibold">{tl('tasks.checkpointBannerTitle', 'PausedForCheckpoint — HITL approval required')}</div>
                <p className="text-caption">
                  {checkpointBanner
                    ? `${checkpointBanner.taskName}: ${checkpointBanner.reason}`
                    : `${checkpointTasks[0]!.name}: ${checkpointTasks[0]!.pendingCheckpointReason || tl('tasks.checkpointDefaultReason', 'Headless Tier 2/3 action paused pending user approval.')}`}
                </p>
              </div>
              <button
                type="button"
                aria-label={t('common.close')}
                onClick={() => {
                  setDismissedCheckpointKey(activeCheckpointKey);
                  setCheckpointBanner(null);
                }}
                className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-md hover:bg-[color-mix(in_srgb,var(--aether-warning-fg)_14%,transparent)] shrink-0"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          )}

          {showAddTask && (
            <form onSubmit={(e) => void handleTaskSubmit(e)} className="p-3 rounded-ae-lg bg-tonal-tile border border-[var(--aether-border)] space-y-2.5">
              <div className={`grid gap-2 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}>
                <label className="space-y-1">
                  <span className="text-caption text-chrome-muted">{tl('tasks.nameLabel', 'Name')}</span>
                  <input type="text" value={taskName} onChange={(e) => setTaskName(e.target.value)} placeholder={tl('tasks.namePlaceholder', 'Daily docs digest')} className={INPUT_CLS} />
                </label>
                <label className="space-y-1">
                  <span className="text-caption text-chrome-muted">{tl('tasks.skillLabel', 'Skill ID')}</span>
                  <input type="text" list="aether-phase4-skill-ids" value={taskSkillId} onChange={(e) => setTaskSkillId(e.target.value)} placeholder={tl('aiPhase4.skillPlaceholder', 'summarize-page')} className={`${INPUT_CLS} font-mono`} />
                  {skillSuggestions.length > 0 && <datalist id="aether-phase4-skill-ids">{skillSuggestions.map((id) => <option key={id} value={id} />)}</datalist>}
                </label>
                <label className="space-y-1">
                  <span className="text-caption text-chrome-muted">{tl('tasks.scheduleLabel', 'Schedule (every:Nm / Nh / cron)')}</span>
                  <input type="text" value={taskScheduleExpr} onChange={(e) => setTaskScheduleExpr(e.target.value)} placeholder={tl('aiPhase4.schedulePlaceholder', 'every:60m')} className={`${INPUT_CLS} font-mono`} />
                </label>
                <label className="space-y-1">
                  <span className="text-caption text-chrome-muted">{tl('tasks.workspaceLabel', 'Workspace')}</span>
                  <select value={taskWorkspaceId} onChange={(e) => setTaskWorkspaceId(e.target.value)} className={INPUT_CLS}>
                    {eligibleWorkspaces.length === 0 ? <option value="ws-default">{tl('aiPhase4.defaultWorkspace', 'Default')}</option> : eligibleWorkspaces.map((ws) => <option key={ws.id} value={ws.id}>{ws.name}</option>)}
                  </select>
                </label>
                <label className="space-y-1">
                  <span className="text-caption text-chrome-muted">{tl('tasks.maxStepsLabel', 'Max Steps (1–12)')}</span>
                  <input type="number" min={1} max={12} value={taskMaxSteps} onChange={(e) => setTaskMaxSteps(Number(e.target.value))} className={`${INPUT_CLS} font-mono tabular-nums`} />
                </label>
                <label className="space-y-1">
                  <span className="text-caption text-chrome-muted">{tl('tasks.maxDurationLabel', 'Max Duration (10–300s)')}</span>
                  <input type="number" min={10} max={300} value={taskMaxDurationSecs} onChange={(e) => setTaskMaxDurationSecs(Number(e.target.value))} className={`${INPUT_CLS} font-mono tabular-nums`} />
                </label>
              </div>
              <label className="block space-y-1">
                <span className="text-caption text-chrome-muted">{tl('tasks.allowedOriginsLabel', 'Allowed Origins (comma-separated)')}</span>
                <input type="text" value={taskAllowedOrigins} onChange={(e) => setTaskAllowedOrigins(e.target.value)} placeholder={tl('aiPhase4.originsPlaceholder', 'https://docs.example.com, https://news.example.com')} className={`${INPUT_CLS} font-mono`} />
              </label>
              {taskFormError && <p role="alert" className="text-caption text-[var(--aether-danger-fg)] font-medium">{taskFormError}</p>}
              <div className="flex items-center justify-end gap-2">
                <button type="button" onClick={() => { setShowAddTask(false); setTaskFormError(null); }} className="aether-btn-secondary px-3 py-1 text-caption">{tl('common.cancel', 'Cancel')}</button>
                <button type="submit" disabled={savingTask} className="aether-btn-primary px-3 py-1 text-caption">
                  {savingTask && <Loader2 aria-hidden="true" className="w-3 h-3 animate-spin motion-reduce:animate-none" />}
                  <span>{tl('tasks.saveTask', 'Save Task')}</span>
                </button>
              </div>
            </form>
          )}

          {loadingTasks ? (
            <div className="py-3 flex items-center justify-center text-chrome-muted"><Loader2 aria-hidden="true" className="w-4 h-4 animate-spin motion-reduce:animate-none" /></div>
          ) : tasks.length === 0 ? (
            <p className="text-caption text-chrome-muted">{tl('tasks.empty', 'No bounded scheduled tasks configured.')}</p>
          ) : (
            <div className="space-y-1.5">
              {tasks.map((task) => {
                const [statusKey, statusFallback, statusCls] = TASK_STATUS_STYLE[task.lastRunStatus] ?? TASK_STATUS_STYLE.idle;
                const isPaused = task.lastRunStatus === 'paused' || !task.enabled;
                return (
                  <div key={task.id} className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-caption">
                    <div className="min-w-0 flex-1 space-y-0.5">
                      <div className="flex items-center gap-1.5 flex-wrap">
                        <span className="font-semibold text-chrome truncate">{task.name}</span>
                        <span className={`aether-badge leading-none ${statusCls}`}>{tl(statusKey, statusFallback)}</span>
                        <span className="font-mono text-micro text-chrome-muted">{task.scheduleExpr}</span>
                      </div>
                      <div className="flex items-center gap-2 flex-wrap font-mono text-micro text-chrome-muted">
                        <span>{task.skillId}</span>
                        <span className="tabular-nums">{task.maxSteps} {tl('tasks.stepsUnit', 'steps')} / {task.maxDurationSecs}s</span>
                        {task.allowedOrigins.length > 0 && <span className="truncate max-w-[240px]">{task.allowedOrigins.join(', ')}</span>}
                      </div>
                    </div>
                    <div className="flex items-center gap-1 shrink-0">
                      <button type="button" disabled={taskBusyId !== null} onClick={() => void handleTaskPauseToggle(task)} aria-label={`${isPaused ? tl('tasks.resume', 'Resume') : tl('tasks.pause', 'Pause')}: ${task.name}`} className="inline-flex items-center gap-1 px-2 py-1 rounded-ae-md bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-caption font-medium text-chrome disabled:opacity-50">
                        {isPaused ? <Play aria-hidden="true" className="w-3 h-3" /> : <Pause aria-hidden="true" className="w-3 h-3" />}
                        <span>{isPaused ? tl('tasks.resume', 'Resume') : tl('tasks.pause', 'Pause')}</span>
                      </button>
                      {confirmDeleteTaskId === task.id ? (
                        <div className="flex items-center gap-1 shrink-0">
                          <button
                            type="button"
                            disabled={taskBusyId !== null}
                            onClick={() => void handleTaskDelete(task.id)}
                            aria-label={`${tl('tasks.confirmDelete', 'Confirm delete')}: ${task.name}`}
                            className="px-2 py-1 rounded-ae-md bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-caption font-semibold hover:opacity-90 disabled:opacity-50"
                          >
                            {tl('common.delete', 'Delete')}
                          </button>
                          <button
                            type="button"
                            disabled={taskBusyId !== null}
                            onClick={() => setConfirmDeleteTaskId(null)}
                            className="px-2 py-1 rounded-ae-md bg-[var(--aether-tonal-surface)] text-caption text-chrome disabled:opacity-50"
                          >
                            {tl('common.cancel', 'Cancel')}
                          </button>
                        </div>
                      ) : (
                        <button type="button" onClick={() => setConfirmDeleteTaskId(task.id)} aria-label={`${tl('tasks.delete', 'Delete')}: ${task.name}`} className="p-1.5 rounded-ae-md hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]">
                          <Trash2 aria-hidden="true" className="w-3.5 h-3.5" />
                        </button>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </div>
    </SettingCard>
  );
};
