import React, { useCallback, useEffect, useMemo, useState } from 'react';
import {
  BookOpen,
  Bot,
  Check,
  CheckCircle2,
  Globe,
  History,
  Pause,
  Play,
  Plus,
  RotateCcw,
  ShieldCheck,
  SlidersHorizontal,
  Timer,
  Trash2,
  X,
} from 'lucide-react';
import type { HistoryEntry, ReadingListItem } from '@shared/types';
import { useI18n } from '../../../i18n';
import {
  useApi,
  useFocusTimer,
  useMetrics,
  useShieldStats,
  useTabsCore,
  useTunnel,
} from '../../../store/useBrowserStore';
import { formatCountdown, getHostname, isInternalUrl, isSafeChromeImageSrc } from '../../../utils/format';
import { getLocalizedWorkspaceName } from '../../TabItem';

export type BentoWidgetId = 'focus' | 'tasks' | 'privacy' | 'brief' | 'continue';

interface BentoPrefs {
  hiddenIds: BentoWidgetId[];
}

interface QuickTaskItem {
  id: string;
  text: string;
  done: boolean;
}

const BENTO_PREFS_KEY = 'aether.ntpBento.v1';
const BENTO_TASKS_KEY = 'aether.ntpTasks.v1';
const MAX_TASKS = 20;

const VALID_WIDGET_IDS: BentoWidgetId[] = ['focus', 'tasks', 'privacy', 'brief', 'continue'];

function loadBentoPrefs(): BentoPrefs {
  try {
    const raw = localStorage.getItem(BENTO_PREFS_KEY);
    if (!raw) return { hiddenIds: [] };
    const parsed = JSON.parse(raw) as Partial<BentoPrefs> | null;
    if (!parsed || !Array.isArray(parsed.hiddenIds)) return { hiddenIds: [] };
    return {
      hiddenIds: parsed.hiddenIds.filter((id): id is BentoWidgetId =>
        VALID_WIDGET_IDS.includes(id as BentoWidgetId)
      ),
    };
  } catch {
    return { hiddenIds: [] };
  }
}

function saveBentoPrefs(prefs: BentoPrefs): void {
  try {
    localStorage.setItem(BENTO_PREFS_KEY, JSON.stringify(prefs));
  } catch {
    // ignore storage quota errors
  }
}

function loadTasks(): QuickTaskItem[] {
  try {
    const raw = localStorage.getItem(BENTO_TASKS_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter(
        (item): item is QuickTaskItem =>
          Boolean(item) &&
          typeof item.id === 'string' &&
          typeof item.text === 'string' &&
          typeof item.done === 'boolean'
      )
      .slice(0, MAX_TASKS);
  } catch {
    return [];
  }
}

function saveTasks(tasks: QuickTaskItem[]): void {
  try {
    localStorage.setItem(BENTO_TASKS_KEY, JSON.stringify(tasks.slice(0, MAX_TASKS)));
  } catch {
    // ignore storage quota errors
  }
}

const BentoHideOverlayButton: React.FC<{
  editing: boolean;
  label: string;
  onHide: () => void;
}> = ({ editing, label, onHide }) => {
  if (!editing) return null;
  return (
    <button
      type="button"
      onClick={onHide}
      aria-label={label}
      title={label}
      className="absolute top-3 right-3 w-6 h-6 rounded-full bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)] shadow-[var(--aether-shadow-rest)] flex items-center justify-center transition-colors z-10"
    >
      <X className="w-3.5 h-3.5" />
    </button>
  );
};

const FocusTimerCard: React.FC<{ editing: boolean; onHide: () => void }> = React.memo(
  ({ editing, onHide }) => {
    const { t } = useI18n();
    const { focusTimer, toggleFocusTimer, resetFocusTimer, setFocusTimerPreset } = useFocusTimer();

    return (
      <article className="relative rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 flex flex-col justify-between gap-4">
        <BentoHideOverlayButton
          editing={editing}
          label={t('bento.hideWidget')}
          onHide={onHide}
        />
        <div className="flex items-center justify-between gap-2 pr-6">
          <div className="flex items-center gap-2 min-w-0">
            <Timer className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
            <h3 className="text-[15px] font-semibold text-chrome truncate">
              {t('bento.focusTitle')}
            </h3>
          </div>
          <div className="flex items-center gap-1 shrink-0">
            {[15, 25, 45].map((mins) => (
              <button
                key={mins}
                type="button"
                onClick={() => setFocusTimerPreset(mins)}
                className={`px-1.5 py-0.5 rounded-md text-[10.5px] font-mono tabular-nums transition-colors ${
                  focusTimer.presetMinutes === mins
                    ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-[var(--aether-tonal-indigo)] font-semibold shadow-[var(--aether-shadow-rest)]'
                    : 'text-chrome-muted hover:text-chrome'
                }`}
              >
                {mins}m
              </button>
            ))}
          </div>
        </div>

        <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] py-6 px-4 text-center space-y-1 shadow-[var(--aether-shadow-rest)]">
          <div className="font-mono text-[38px] font-bold tracking-tight tabular-nums text-[var(--aether-tonal-indigo)] leading-none">
            {formatCountdown(focusTimer.secondsLeft)}
          </div>
          <div className="text-[12px] text-chrome-muted">
            {focusTimer.running ? t('bento.focusActive') : t('bento.focusSessionSubtitle')}
          </div>
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={toggleFocusTimer}
            className="flex-1 h-10 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[13px] font-semibold inline-flex items-center justify-center gap-2 transition-opacity"
          >
            {focusTimer.running ? (
              <>
                <Pause className="w-3.5 h-3.5" />
                <span>{t('bento.focusPause')}</span>
              </>
            ) : (
              <>
                <Play className="w-3.5 h-3.5" />
                <span>{t('bento.focusStart')}</span>
              </>
            )}
          </button>
          <button
            type="button"
            onClick={resetFocusTimer}
            aria-label={t('bento.focusReset')}
            title={t('bento.focusReset')}
            className="w-10 h-10 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary shadow-[var(--aether-shadow-rest)] flex items-center justify-center transition-colors shrink-0"
          >
            <RotateCcw className="w-3.5 h-3.5" />
          </button>
        </div>
      </article>
    );
  }
);
FocusTimerCard.displayName = 'FocusTimerCard';

const DailyBriefCard: React.FC<{
  editing: boolean;
  onHide: () => void;
  onOpenAi: (prompt?: string) => void;
}> = React.memo(({ editing, onHide, onOpenAi }) => {
  const { t } = useI18n();
  const api = useApi();
  const { workspaceTabs, activeWorkspace } = useTabsCore();
  const [readingItems, setReadingItems] = useState<ReadingListItem[]>([]);

  useEffect(() => {
    let active = true;
    api.readingList
      .list()
      .then((items) => {
        if (active && Array.isArray(items)) setReadingItems(items.filter((x) => !x.isRead));
      })
      .catch(() => {
        // ignore IPC errors in unit tests
      });
    return () => {
      active = false;
    };
  }, [api]);

  const topHeadline = readingItems[0]?.title;
  const openCount = workspaceTabs.length;
  const wsName = getLocalizedWorkspaceName(activeWorkspace, t);

  return (
    <article className="relative rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 flex flex-col justify-between gap-3">
      <BentoHideOverlayButton
        editing={editing}
        label={t('bento.hideWidget')}
        onHide={onHide}
      />
      <div className="flex items-center justify-between gap-2 pr-6">
        <div className="flex items-center gap-2 min-w-0">
          <BookOpen className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
          <h3 className="text-[15px] font-semibold text-chrome truncate">
            {t('bento.briefTitle')}
          </h3>
        </div>
      </div>

      <div className="space-y-2">
        <div className="rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] px-3.5 py-2.5 space-y-0.5 shadow-[var(--aether-shadow-rest)]">
          <div className="font-mono text-[10px] font-semibold tracking-wider text-[var(--aether-tonal-teal)] uppercase">
            {t('bento.briefWorkspaceEyebrow')}
          </div>
          <p className="text-[12px] text-chrome-secondary leading-snug truncate">
            {t('bento.briefWorkspaceSummary', {
              workspace: wsName,
              count: String(openCount),
            })}
          </p>
        </div>

        <div className="rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] px-3.5 py-2.5 space-y-0.5 shadow-[var(--aether-shadow-rest)]">
          <div className="font-mono text-[10px] font-semibold tracking-wider text-chrome-muted uppercase">
            {t('bento.briefReadingEyebrow')}
          </div>
          <p className="text-[12px] text-chrome-secondary leading-snug line-clamp-2">
            {topHeadline ? topHeadline : t('bento.briefReadingEmpty')}
          </p>
        </div>

        <button
          type="button"
          onClick={() => onOpenAi(t('palette.aiSynthesizeTabs'))}
          className="w-full text-left rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] px-3.5 py-2.5 space-y-0.5 shadow-[var(--aether-shadow-rest)] transition-colors"
        >
          <div className="font-mono text-[10px] font-semibold tracking-wider text-[var(--aether-tonal-indigo)] uppercase">
            {t('bento.briefAiEyebrow')}
          </div>
          <div className="flex items-center justify-between gap-2 text-[12px] font-semibold text-chrome">
            <span className="truncate">{t('bento.briefAskAi')}</span>
            <Bot className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)] shrink-0" />
          </div>
        </button>
      </div>
    </article>
  );
});
DailyBriefCard.displayName = 'DailyBriefCard';

const QuickTasksCard: React.FC<{ editing: boolean; onHide: () => void }> = React.memo(
  ({ editing, onHide }) => {
    const { t } = useI18n();
    const [tasks, setTasks] = useState<QuickTaskItem[]>(() => loadTasks());
    const [draft, setDraft] = useState('');

    useEffect(() => {
      saveTasks(tasks);
    }, [tasks]);

    const doneCount = useMemo(() => tasks.filter((item) => item.done).length, [tasks]);

    const handleAdd = useCallback(
      (e: React.FormEvent) => {
        e.preventDefault();
        const trimmed = draft.trim();
        if (!trimmed) return;
        setTasks((prev) => [
          {
            id: `task-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
            text: trimmed,
            done: false,
          },
          ...prev.slice(0, MAX_TASKS - 1),
        ]);
        setDraft('');
      },
      [draft]
    );

    const toggleTask = useCallback((id: string) => {
      setTasks((prev) =>
        prev.map((item) => (item.id === id ? { ...item, done: !item.done } : item))
      );
    }, []);

    const removeTask = useCallback((id: string) => {
      setTasks((prev) => prev.filter((item) => item.id !== id));
    }, []);

    return (
      <article className="relative rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 flex flex-col justify-between gap-3">
        <BentoHideOverlayButton
          editing={editing}
          label={t('bento.hideWidget')}
          onHide={onHide}
        />
        <div className="flex items-center justify-between gap-2 pr-6">
          <div className="flex items-center gap-2 min-w-0">
            <CheckCircle2 className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />
            <h3 className="text-[15px] font-semibold text-chrome truncate">
              {t('bento.tasksTitle')}
            </h3>
          </div>
          <span className="font-mono text-[11px] tabular-nums px-2 py-0.5 rounded-full bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome-muted shadow-[var(--aether-shadow-rest)] shrink-0">
            {t('bento.tasksDoneCount', {
              done: String(doneCount),
              total: String(tasks.length),
            })}
          </span>
        </div>

        <div className="flex-1 min-h-[104px] max-h-[144px] overflow-y-auto space-y-2 pr-0.5">
          {tasks.length === 0 ? (
            <div className="h-full min-h-[96px] rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))]/70 flex items-center justify-center px-3 text-[12px] text-chrome-muted text-center">
              {t('bento.tasksEmpty')}
            </div>
          ) : (
            tasks.slice(0, 5).map((item) => (
              <div
                key={item.id}
                className="group flex items-center justify-between gap-2.5 px-3.5 py-2.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]"
              >
                <button
                  type="button"
                  onClick={() => toggleTask(item.id)}
                  className="flex items-center gap-2.5 min-w-0 flex-1 text-left"
                >
                  <span
                    className={`w-[18px] h-[18px] rounded-full border flex items-center justify-center shrink-0 transition-colors ${
                      item.done
                        ? 'bg-[var(--aether-tonal-indigo)] border-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                        : 'border-chrome-strong bg-transparent'
                    }`}
                  >
                    {item.done && <Check className="w-2.5 h-2.5" />}
                  </span>
                  <span
                    className={`text-[12.5px] leading-snug truncate ${
                      item.done ? 'line-through text-chrome-muted' : 'text-chrome'
                    }`}
                  >
                    {item.text}
                  </span>
                </button>
                <button
                  type="button"
                  onClick={() => removeTask(item.id)}
                  aria-label={t('common.delete')}
                  className="opacity-0 group-hover:opacity-100 focus:opacity-100 text-chrome-muted hover:text-[var(--aether-danger-fg)] p-0.5 transition-opacity shrink-0"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </div>
            ))
          )}
        </div>

        <form onSubmit={handleAdd} className="flex items-center gap-2">
          <input
            type="text"
            value={draft}
            maxLength={120}
            onChange={(e) => setDraft(e.target.value)}
            placeholder={t('bento.tasksPlaceholder')}
            aria-label={t('bento.tasksPlaceholder')}
            className="flex-1 min-w-0 h-9 px-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent text-[12px] text-chrome placeholder:text-chrome-muted outline-none shadow-[var(--aether-shadow-rest)] transition-colors"
          />
          <button
            type="submit"
            aria-label={t('bento.tasksAdd')}
            className="w-9 h-9 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary shadow-[var(--aether-shadow-rest)] flex items-center justify-center transition-colors shrink-0"
          >
            <Plus className="w-4 h-4" />
          </button>
        </form>
      </article>
    );
  }
);
QuickTasksCard.displayName = 'QuickTasksCard';

const ContinueBrowsingCard: React.FC<{
  editing: boolean;
  recentHistory: HistoryEntry[];
  closedTabsCount: number;
  onHide: () => void;
  onOpenUrl: (url: string) => void;
  onReopenClosed: () => void;
}> = React.memo(
  ({ editing, recentHistory, closedTabsCount, onHide, onOpenUrl, onReopenClosed }) => {
    const { t } = useI18n();
    const { workspaceTabs } = useTabsCore();

    const previewItems = useMemo(() => {
      if (recentHistory.length > 0) {
        return recentHistory.slice(0, 2).map((entry) => ({
          id: entry.id,
          url: entry.url,
          title: entry.title || getHostname(entry.url) || entry.url,
          favicon: entry.favicon,
        }));
      }
      return workspaceTabs
        .filter((tab) => !isInternalUrl(tab.url))
        .slice(0, 2)
        .map((tab) => ({
          id: tab.id,
          url: tab.url,
          title: tab.title || getHostname(tab.url) || tab.url,
          favicon: tab.favicon,
        }));
    }, [recentHistory, workspaceTabs]);

    return (
      <article className="relative rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 flex flex-col justify-between gap-3.5 md:col-span-2">
        <BentoHideOverlayButton
          editing={editing}
          label={t('bento.hideWidget')}
          onHide={onHide}
        />
        <div className="flex items-center justify-between gap-2 pr-6">
          <div className="flex items-center gap-2 min-w-0">
            <History className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />
            <h3 className="text-[15px] font-semibold text-chrome truncate">
              {t('bento.continueTitle')}
            </h3>
          </div>
          {closedTabsCount > 0 && (
            <button
              type="button"
              onClick={onReopenClosed}
              className="text-[11.5px] font-medium text-[var(--aether-tonal-teal)] hover:underline shrink-0"
            >
              {t('bento.reopenLast')}
            </button>
          )}
        </div>

        {previewItems.length === 0 ? (
          <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] px-4 py-6 text-[12.5px] text-chrome-muted text-center shadow-[var(--aether-shadow-rest)]">
            {t('bento.continueEmpty')}
          </div>
        ) : (
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            {previewItems.map((item) => {
              const host = getHostname(item.url) || item.url;
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => onOpenUrl(item.url)}
                  className="flex items-center gap-3.5 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] p-3 text-left shadow-[var(--aether-shadow-rest)] hover:shadow-[var(--aether-shadow-bento)] transition-shadow"
                >
                  <div className="w-14 h-12 rounded-[10px] bg-[var(--aether-tonal-surface)] flex items-center justify-center shrink-0">
                    {isSafeChromeImageSrc(item.favicon) ? (
                      <img
                        src={item.favicon}
                        alt=""
                        className="w-5 h-5 rounded-sm object-contain"
                      />
                    ) : (
                      <Globe className="w-5 h-5 text-[var(--aether-tonal-indigo)]" />
                    )}
                  </div>
                  <div className="min-w-0 flex-1 space-y-0.5">
                    <div className="font-mono text-[11px] text-[var(--aether-tonal-teal)] truncate">
                      {host}
                    </div>
                    <div className="text-[13px] font-semibold text-chrome truncate">
                      {item.title}
                    </div>
                  </div>
                </button>
              );
            })}
          </div>
        )}
      </article>
    );
  }
);
ContinueBrowsingCard.displayName = 'ContinueBrowsingCard';

const PrivacyPerfCard: React.FC<{
  editing: boolean;
  onHide: () => void;
  onOpenTunnel: () => void;
}> = React.memo(({ editing, onHide, onOpenTunnel }) => {
  const { t } = useI18n();
  const { shieldStats } = useShieldStats();
  const { metrics } = useMetrics();
  const { tunnelStatus } = useTunnel();

  const totalBlocked = shieldStats?.totalBlocked ?? 0;
  const savedMb = Math.round(metrics?.estimatedMemorySavedMB ?? 0);
  const formattedRam =
    savedMb >= 1024 ? `${(savedMb / 1024).toFixed(1)} GB` : `${savedMb} MB`;
  const tunnelConnected = tunnelStatus?.state === 'connected';

  return (
    <article className="relative rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 flex flex-col justify-between gap-3.5">
      <BentoHideOverlayButton
        editing={editing}
        label={t('bento.hideWidget')}
        onHide={onHide}
      />
      <div className="flex items-center justify-between gap-2 pr-6">
        <div className="flex items-center gap-2 min-w-0">
          <ShieldCheck className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
          <h3 className="text-[15px] font-semibold text-chrome truncate">
            {t('bento.privacyTitle')}
          </h3>
        </div>
        <button
          type="button"
          onClick={onOpenTunnel}
          className={`px-2.5 py-0.5 rounded-full text-[10.5px] font-semibold shrink-0 transition-colors ${
            tunnelConnected
              ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
              : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome-muted hover:text-chrome shadow-[var(--aether-shadow-rest)]'
          }`}
        >
          {t('bento.tunnelBadge')}
        </button>
      </div>

      <div className="grid grid-cols-2 gap-3">
        <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] p-3.5 flex flex-col justify-between gap-1.5 shadow-[var(--aether-shadow-rest)]">
          <div className="font-display text-[26px] font-bold tabular-nums text-[var(--aether-tonal-teal)] leading-none">
            {totalBlocked}
          </div>
          <div className="text-[11.5px] text-chrome-muted leading-snug">
            {t('bento.trackersBlocked')}
          </div>
        </div>
        <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] p-3.5 flex flex-col justify-between gap-1.5 shadow-[var(--aether-shadow-rest)]">
          <div className="font-display text-[26px] font-bold tabular-nums text-[var(--aether-tonal-indigo)] leading-none">
            {formattedRam}
          </div>
          <div className="text-[11.5px] text-chrome-muted leading-snug">
            {t('bento.ramSaved')}
          </div>
        </div>
      </div>
    </article>
  );
});
PrivacyPerfCard.displayName = 'PrivacyPerfCard';

export interface NtpBentoGridProps {
  isPrivateMode: boolean;
  recentHistory: HistoryEntry[];
  closedTabsCount: number;
  editing?: boolean;
  onToggleEditing?: () => void;
  hideToolbar?: boolean;
  onOpenUrl: (url: string) => void;
  onReopenClosed: () => void;
  onOpenTunnel: () => void;
  onOpenAi: (prompt?: string) => void;
}

export const NtpBentoGrid: React.FC<NtpBentoGridProps> = React.memo(
  ({
    isPrivateMode,
    recentHistory,
    closedTabsCount,
    editing: controlledEditing,
    onToggleEditing,
    hideToolbar = false,
    onOpenUrl,
    onReopenClosed,
    onOpenTunnel,
    onOpenAi,
  }) => {
    const { t } = useI18n();
    const [prefs, setPrefs] = useState<BentoPrefs>(() => loadBentoPrefs());
    const [internalEditing, setInternalEditing] = useState(false);

    const editing =
      typeof controlledEditing === 'boolean' ? controlledEditing : internalEditing;
    const toggleEditing = onToggleEditing ?? (() => setInternalEditing((v) => !v));

    useEffect(() => {
      if (!isPrivateMode) {
        saveBentoPrefs(prefs);
      }
    }, [prefs, isPrivateMode]);

    const hideWidget = useCallback((id: BentoWidgetId) => {
      setPrefs((prev) =>
        prev.hiddenIds.includes(id) ? prev : { hiddenIds: [...prev.hiddenIds, id] }
      );
    }, []);

    const restoreAll = useCallback(() => {
      setPrefs({ hiddenIds: [] });
      setInternalEditing(false);
    }, []);

    if (isPrivateMode) return null;

    const isVisible = (id: BentoWidgetId) => !prefs.hiddenIds.includes(id);

    return (
      <section aria-label="Bento Dashboard" className="w-full space-y-3.5">
        {(!hideToolbar || prefs.hiddenIds.length > 0) && (
          <div className="flex items-center justify-end gap-2">
            {prefs.hiddenIds.length > 0 && (
              <button
                type="button"
                onClick={restoreAll}
                className="h-8 px-3 rounded-[10px] bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-[12px] font-medium text-[var(--aether-tonal-teal)] inline-flex items-center gap-1.5 transition-colors"
              >
                <RotateCcw className="w-3.5 h-3.5" />
                <span>{t('bento.restoreAll')}</span>
              </button>
            )}
            {!hideToolbar && (
              <button
                type="button"
                onClick={toggleEditing}
                className={`h-8 px-3 rounded-[10px] text-[12px] font-medium inline-flex items-center gap-1.5 transition-colors ${
                  editing
                    ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                    : 'bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary'
                }`}
              >
                <SlidersHorizontal className="w-3.5 h-3.5" />
                <span>{editing ? t('bento.doneEditing') : t('bento.customize')}</span>
              </button>
            )}
          </div>
        )}

        <div className="grid grid-cols-1 md:grid-cols-3 gap-4 items-stretch">
          {isVisible('focus') && (
            <FocusTimerCard editing={editing} onHide={() => hideWidget('focus')} />
          )}
          {isVisible('brief') && (
            <DailyBriefCard
              editing={editing}
              onHide={() => hideWidget('brief')}
              onOpenAi={onOpenAi}
            />
          )}
          {isVisible('tasks') && (
            <QuickTasksCard editing={editing} onHide={() => hideWidget('tasks')} />
          )}
          {isVisible('continue') && (
            <ContinueBrowsingCard
              editing={editing}
              recentHistory={recentHistory}
              closedTabsCount={closedTabsCount}
              onHide={() => hideWidget('continue')}
              onOpenUrl={onOpenUrl}
              onReopenClosed={onReopenClosed}
            />
          )}
          {isVisible('privacy') && (
            <PrivacyPerfCard
              editing={editing}
              onHide={() => hideWidget('privacy')}
              onOpenTunnel={onOpenTunnel}
            />
          )}
        </div>
      </section>
    );
  }
);
NtpBentoGrid.displayName = 'NtpBentoGrid';
