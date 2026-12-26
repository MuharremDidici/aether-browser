import React, { useEffect, useRef, useState, type MutableRefObject } from 'react';
import { AlertTriangle, Clock, Loader2, Pause, Play, Plus, Shield, Trash2, X } from 'lucide-react';
import type { AetherAPI } from '@shared/ipc';
import type { ScheduledPilotTask, Workspace } from '@shared/types';
import type { ToastTone } from '../../../../store/types';
import { logIgnoredError } from '../../../../utils/logIgnoredError';
import { INPUT_CLS, TASK_STATUS_STYLE } from './phase4Constants';

interface AiScheduledTasksSubsectionProps {
  api: AetherAPI;
  compact: boolean;
  mountedRef: MutableRefObject<boolean>;
  tasks: ScheduledPilotTask[];
  setTasks: React.Dispatch<React.SetStateAction<ScheduledPilotTask[]>>;
  loadingTasks: boolean;
  skillSuggestions: string[];
  taskSkillId: string;
  setTaskSkillId: React.Dispatch<React.SetStateAction<string>>;
  eligibleWorkspaces: Workspace[];
  defaultWorkspaceId: string;
  checkpointBanner: { taskName: string; reason: string } | null;
  setCheckpointBanner: React.Dispatch<
    React.SetStateAction<{ taskName: string; reason: string } | null>
  >;
  dismissedCheckpointKey: string | null;
  setDismissedCheckpointKey: React.Dispatch<React.SetStateAction<string | null>>;
  closeLabel: string;
  showToast: (message: string, tone?: ToastTone) => void;
  tl: (key: string, fallback: string) => string;
}

export const AiScheduledTasksSubsection: React.FC<AiScheduledTasksSubsectionProps> = ({
  api,
  compact,
  mountedRef,
  tasks,
  setTasks,
  loadingTasks,
  skillSuggestions,
  taskSkillId,
  setTaskSkillId,
  eligibleWorkspaces,
  defaultWorkspaceId,
  checkpointBanner,
  setCheckpointBanner,
  dismissedCheckpointKey,
  setDismissedCheckpointKey,
  closeLabel,
  showToast,
  tl,
}) => {
  const [confirmDeleteTaskId, setConfirmDeleteTaskId] = useState<string | null>(null);
  const [taskBusyId, setTaskBusyId] = useState<string | null>(null);
  const taskBusyRef = useRef<string | null>(null);
  const savingTaskRef = useRef(false);

  const [showAddTask, setShowAddTask] = useState(false);
  const [taskName, setTaskName] = useState('');
  const [taskScheduleExpr, setTaskScheduleExpr] = useState('every:60m');
  const [taskWorkspaceId, setTaskWorkspaceId] = useState(defaultWorkspaceId);
  const [taskMaxSteps, setTaskMaxSteps] = useState(6);
  const [taskMaxDurationSecs, setTaskMaxDurationSecs] = useState(90);
  const [taskAllowedOrigins, setTaskAllowedOrigins] = useState('');
  const [taskFormError, setTaskFormError] = useState<string | null>(null);
  const [savingTask, setSavingTask] = useState(false);

  useEffect(() => {
    setTaskWorkspaceId((prev) =>
      eligibleWorkspaces.some((ws) => ws.id === prev) ? prev : defaultWorkspaceId
    );
  }, [eligibleWorkspaces, defaultWorkspaceId]);

  const handleTaskPauseToggle = async (task: ScheduledPilotTask) => {
    if (taskBusyRef.current) return;
    if (typeof api.pilot?.tasksPause !== 'function') {
      showToast(tl('tasks.unavailable', 'Scheduled Tasks backend is unavailable.'), 'error');
      return;
    }
    const nextPaused = task.lastRunStatus !== 'paused' && task.enabled;
    taskBusyRef.current = task.id;
    setTaskBusyId(task.id);
    try {
      const res = await api.pilot.tasksPause({ id: task.id, paused: nextPaused });
      if (!mountedRef.current) return;
      if (!res?.ok) {
        showToast(res?.error || tl('tasks.updateFailed', 'Failed to update task.'), 'error');
        return;
      }
      if (Array.isArray(res.tasks)) setTasks(res.tasks);
      else if (res.task) {
        setTasks((prev) => prev.map((item) => (item.id === res.task!.id ? res.task! : item)));
      }
    } catch (err) {
      logIgnoredError('AiPhase4Card.taskPause', err);
      if (mountedRef.current) {
        showToast(tl('tasks.updateFailed', 'Failed to update task.'), 'error');
      }
    } finally {
      taskBusyRef.current = null;
      if (mountedRef.current) setTaskBusyId(null);
    }
  };

  const handleTaskDelete = async (id: string) => {
    if (taskBusyRef.current) return;
    if (typeof api.pilot?.tasksDelete !== 'function') {
      showToast(tl('tasks.unavailable', 'Scheduled Tasks backend is unavailable.'), 'error');
      return;
    }
    taskBusyRef.current = id;
    setTaskBusyId(id);
    try {
      const res = await api.pilot.tasksDelete(id);
      if (!mountedRef.current) return;
      if (!res?.ok) {
        showToast(res?.error || tl('tasks.deleteFailed', 'Failed to delete task.'), 'error');
        return;
      }
      if (Array.isArray(res.tasks)) setTasks(res.tasks);
      else setTasks((prev) => prev.filter((item) => item.id !== id));
      setConfirmDeleteTaskId(null);
      setCheckpointBanner(null);
      showToast(tl('tasks.deleted', 'Scheduled task deleted.'), 'info');
    } catch (err) {
      logIgnoredError('AiPhase4Card.taskDelete', err);
      if (mountedRef.current) {
        showToast(tl('tasks.deleteFailed', 'Failed to delete task.'), 'error');
      }
    } finally {
      taskBusyRef.current = null;
      if (mountedRef.current) setTaskBusyId(null);
    }
  };

  const handleTaskSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (savingTaskRef.current) return;
    const name = taskName.trim();
    const skillId = taskSkillId.trim();
    const scheduleExpr = taskScheduleExpr.trim();
    const steps = Math.trunc(taskMaxSteps);
    const duration = Math.trunc(taskMaxDurationSecs);
    const origins = taskAllowedOrigins
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);

    if (!name) {
      setTaskFormError(tl('tasks.validationName', 'Task name is required.'));
      return;
    }
    if (!skillId) {
      setTaskFormError(tl('tasks.validationSkill', 'Skill ID is required.'));
      return;
    }
    if (!scheduleExpr) {
      setTaskFormError(tl('tasks.validationSchedule', 'Schedule expression is required.'));
      return;
    }
    if (!Number.isFinite(steps) || steps < 1 || steps > 12) {
      setTaskFormError(tl('tasks.validationSteps', 'Max steps must be between 1 and 12.'));
      return;
    }
    if (!Number.isFinite(duration) || duration < 10 || duration > 300) {
      setTaskFormError(
        tl('tasks.validationDuration', 'Max duration must be between 10 and 300 seconds.')
      );
      return;
    }
    if (typeof api.pilot?.tasksUpsert !== 'function') {
      setTaskFormError(tl('tasks.unavailable', 'Scheduled Tasks backend is unavailable.'));
      return;
    }

    setTaskFormError(null);
    savingTaskRef.current = true;
    setSavingTask(true);
    try {
      const res = await api.pilot.tasksUpsert({
        name,
        skillId,
        scheduleExpr,
        workspaceId: taskWorkspaceId || defaultWorkspaceId,
        maxSteps: steps,
        maxDurationSecs: duration,
        allowedOrigins: origins,
        enabled: true,
      });
      if (!mountedRef.current) return;
      if (!res?.ok) {
        setTaskFormError(res?.error || tl('tasks.saveFailed', 'Failed to save scheduled task.'));
        return;
      }
      if (Array.isArray(res.tasks)) setTasks(res.tasks);
      else if (res.task) setTasks((prev) => [...prev, res.task!]);
      setTaskName('');
      setTaskAllowedOrigins('');
      setShowAddTask(false);
      showToast(tl('tasks.saved', 'Scheduled task saved.'), 'success');
    } catch (err) {
      if (!mountedRef.current) return;
      setTaskFormError(
        err instanceof Error ? err.message : tl('tasks.saveFailed', 'Failed to save scheduled task.')
      );
    } finally {
      savingTaskRef.current = false;
      if (mountedRef.current) setSavingTask(false);
    }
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
    <div className="space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="space-y-1 min-w-0">
          <div className="flex items-center gap-2 flex-wrap">
            <Clock aria-hidden="true" className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
            <span className="text-body font-semibold text-chrome">
              {tl('tasks.sectionTitle', 'Unified Policy & Bounded Scheduled Tasks')}
            </span>
          </div>
          <span className="aether-badge bg-tonal-tile border border-chrome text-chrome-secondary font-normal">
            <Shield aria-hidden="true" className="w-3 h-3 text-[var(--aether-tonal-teal)] shrink-0" />
            <span>
              {tl(
                'tasks.unifiedPolicyBadge',
                'Single policy engine governs Pilot, Skills, Scheduled Tasks & MCP; headless Tier 2/3 actions auto-pause for HITL checkpoint'
              )}
            </span>
          </span>
        </div>
        <button
          type="button"
          onClick={() => setShowAddTask((v) => !v)}
          className="inline-flex items-center gap-1 px-2.5 py-1 rounded-ae-lg bg-tonal-teal-soft text-tonal-on-teal-soft text-caption font-semibold hover:opacity-90 shrink-0"
        >
          <Plus aria-hidden="true" className="w-3.5 h-3.5" />
          <span>{tl('tasks.addTask', 'Add Task')}</span>
        </button>
      </div>

      {showCheckpointBanner && (
        <div
          role="alert"
          data-testid="tasks-checkpoint-banner"
          className="flex items-start gap-2 px-3 py-2 rounded-ae-lg bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-caption text-[var(--aether-warning-fg)]"
        >
          <AlertTriangle aria-hidden="true" className="w-4 h-4 shrink-0 mt-0.5" />
          <div className="min-w-0 flex-1 space-y-0.5">
            <div className="font-semibold">
              {tl('tasks.checkpointBannerTitle', 'PausedForCheckpoint — HITL approval required')}
            </div>
            <p className="text-caption">
              {checkpointBanner
                ? `${checkpointBanner.taskName}: ${checkpointBanner.reason}`
                : `${checkpointTasks[0]!.name}: ${
                    checkpointTasks[0]!.pendingCheckpointReason ||
                    tl(
                      'tasks.checkpointDefaultReason',
                      'Headless Tier 2/3 action paused pending user approval.'
                    )
                  }`}
            </p>
          </div>
          <button
            type="button"
            aria-label={closeLabel}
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
        <form
          onSubmit={(e) => void handleTaskSubmit(e)}
          className="p-3 rounded-ae-lg bg-tonal-tile border border-chrome space-y-2.5"
        >
          <div className={`grid gap-2 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}>
            <label className="space-y-1">
              <span className="text-caption text-chrome-muted">{tl('tasks.nameLabel', 'Name')}</span>
              <input
                type="text"
                value={taskName}
                onChange={(e) => setTaskName(e.target.value)}
                placeholder={tl('tasks.namePlaceholder', 'Daily docs digest')}
                className={INPUT_CLS}
              />
            </label>
            <label className="space-y-1">
              <span className="text-caption text-chrome-muted">
                {tl('tasks.skillLabel', 'Skill ID')}
              </span>
              <input
                type="text"
                list="aether-phase4-skill-ids"
                value={taskSkillId}
                onChange={(e) => setTaskSkillId(e.target.value)}
                placeholder={tl('aiPhase4.skillPlaceholder', 'summarize-page')}
                className={`${INPUT_CLS} font-mono`}
              />
              {skillSuggestions.length > 0 && (
                <datalist id="aether-phase4-skill-ids">
                  {skillSuggestions.map((id) => (
                    <option key={id} value={id} />
                  ))}
                </datalist>
              )}
            </label>
            <label className="space-y-1">
              <span className="text-caption text-chrome-muted">
                {tl('tasks.scheduleLabel', 'Schedule (every:Nm / Nh / cron)')}
              </span>
              <input
                type="text"
                value={taskScheduleExpr}
                onChange={(e) => setTaskScheduleExpr(e.target.value)}
                placeholder={tl('aiPhase4.schedulePlaceholder', 'every:60m')}
                className={`${INPUT_CLS} font-mono`}
              />
            </label>
            <label className="space-y-1">
              <span className="text-caption text-chrome-muted">
                {tl('tasks.workspaceLabel', 'Workspace')}
              </span>
              <select
                value={taskWorkspaceId}
                onChange={(e) => setTaskWorkspaceId(e.target.value)}
                className={INPUT_CLS}
              >
                {eligibleWorkspaces.length === 0 ? (
                  <option value="ws-default">
                    {tl('aiPhase4.defaultWorkspace', 'Default')}
                  </option>
                ) : (
                  eligibleWorkspaces.map((ws) => (
                    <option key={ws.id} value={ws.id}>
                      {ws.name}
                    </option>
                  ))
                )}
              </select>
            </label>
            <label className="space-y-1">
              <span className="text-caption text-chrome-muted">
                {tl('tasks.maxStepsLabel', 'Max Steps (1–12)')}
              </span>
              <input
                type="number"
                min={1}
                max={12}
                value={taskMaxSteps}
                onChange={(e) => setTaskMaxSteps(Number(e.target.value))}
                className={`${INPUT_CLS} font-mono tabular-nums`}
              />
            </label>
            <label className="space-y-1">
              <span className="text-caption text-chrome-muted">
                {tl('tasks.maxDurationLabel', 'Max Duration (10–300s)')}
              </span>
              <input
                type="number"
                min={10}
                max={300}
                value={taskMaxDurationSecs}
                onChange={(e) => setTaskMaxDurationSecs(Number(e.target.value))}
                className={`${INPUT_CLS} font-mono tabular-nums`}
              />
            </label>
          </div>
          <label className="block space-y-1">
            <span className="text-caption text-chrome-muted">
              {tl('tasks.allowedOriginsLabel', 'Allowed Origins (comma-separated)')}
            </span>
            <input
              type="text"
              value={taskAllowedOrigins}
              onChange={(e) => setTaskAllowedOrigins(e.target.value)}
              placeholder={tl(
                'aiPhase4.originsPlaceholder',
                'https://docs.example.com, https://news.example.com'
              )}
              className={`${INPUT_CLS} font-mono`}
            />
          </label>
          {taskFormError && (
            <p role="alert" className="text-caption text-[var(--aether-danger-fg)] font-medium">
              {taskFormError}
            </p>
          )}
          <div className="flex items-center justify-end gap-2">
            <button
              type="button"
              onClick={() => {
                setShowAddTask(false);
                setTaskFormError(null);
              }}
              className="aether-btn-secondary px-3 py-1 text-caption"
            >
              {tl('common.cancel', 'Cancel')}
            </button>
            <button type="submit" disabled={savingTask} className="aether-btn-primary px-3 py-1 text-caption">
              {savingTask && (
                <Loader2 aria-hidden="true" className="w-3 h-3 animate-spin motion-reduce:animate-none" />
              )}
              <span>{tl('tasks.saveTask', 'Save Task')}</span>
            </button>
          </div>
        </form>
      )}

      {loadingTasks ? (
        <div className="py-3 flex items-center justify-center text-chrome-muted">
          <Loader2 aria-hidden="true" className="w-4 h-4 animate-spin motion-reduce:animate-none" />
        </div>
      ) : tasks.length === 0 ? (
        <p className="text-caption text-chrome-muted">
          {tl('tasks.empty', 'No bounded scheduled tasks configured.')}
        </p>
      ) : (
        <div className="space-y-1.5">
          {tasks.map((task) => {
            const [statusKey, statusFallback, statusCls] =
              TASK_STATUS_STYLE[task.lastRunStatus] ?? TASK_STATUS_STYLE.idle;
            const isPaused = task.lastRunStatus === 'paused' || !task.enabled;
            return (
              <div
                key={task.id}
                className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-caption"
              >
                <div className="min-w-0 flex-1 space-y-0.5">
                  <div className="flex items-center gap-1.5 flex-wrap">
                    <span className="font-semibold text-chrome truncate">{task.name}</span>
                    <span className={`aether-badge leading-none ${statusCls}`}>
                      {tl(statusKey, statusFallback)}
                    </span>
                    <span className="font-mono text-micro text-chrome-muted">
                      {task.scheduleExpr}
                    </span>
                  </div>
                  <div className="flex items-center gap-2 flex-wrap font-mono text-micro text-chrome-muted">
                    <span>{task.skillId}</span>
                    <span className="tabular-nums">
                      {task.maxSteps} {tl('tasks.stepsUnit', 'steps')} / {task.maxDurationSecs}s
                    </span>
                    {task.allowedOrigins.length > 0 && (
                      <span className="truncate max-w-[240px]">
                        {task.allowedOrigins.join(', ')}
                      </span>
                    )}
                  </div>
                </div>
                <div className="flex items-center gap-1 shrink-0">
                  <button
                    type="button"
                    disabled={taskBusyId !== null}
                    onClick={() => void handleTaskPauseToggle(task)}
                    aria-label={`${isPaused ? tl('tasks.resume', 'Resume') : tl('tasks.pause', 'Pause')}: ${task.name}`}
                    className="inline-flex items-center gap-1 px-2 py-1 rounded-ae-md bg-tonal-surface hover:bg-tonal-surface-high text-caption font-medium text-chrome disabled:opacity-50"
                  >
                    {isPaused ? (
                      <Play aria-hidden="true" className="w-3 h-3" />
                    ) : (
                      <Pause aria-hidden="true" className="w-3 h-3" />
                    )}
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
                        className="px-2 py-1 rounded-ae-md bg-tonal-surface text-caption text-chrome disabled:opacity-50"
                      >
                        {tl('common.cancel', 'Cancel')}
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      onClick={() => setConfirmDeleteTaskId(task.id)}
                      aria-label={`${tl('tasks.delete', 'Delete')}: ${task.name}`}
                      className="p-1.5 rounded-ae-md hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                    >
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
  );
};
