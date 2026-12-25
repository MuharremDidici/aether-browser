import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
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
  Timer,
  Trash2,
  X,
} from 'lucide-react';
import type { HistoryEntry, ReadingListItem } from '@shared/types';
import { useI18n } from '../../../../i18n';
import {
  useApi,
  useFocusTimer,
  useMetrics,
  useShieldStats,
  useTabsList,
  useTunnel,
  useWorkspaceSummary,
  useWorkspaceTabsCount,
} from '../../../../store/useBrowserStore';
import {
  formatCountdown,
  getHostname,
  isInternalUrl,
  isSafeChromeImageSrc,
} from '../../../../utils/format';
import { logIgnoredError } from '../../../../utils/logIgnoredError';
import { getLocalizedWorkspaceName } from '../../../TabItem';
import {
  BENTO_TASKS_KEY,
  MAX_TASKS,
  loadTasks,
  saveTasks,
  type QuickTaskItem,
} from './bentoStorage';

export const BentoHideOverlayButton: React.FC<{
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
      className="absolute top-3 end-3 w-6 h-6 min-w-6 min-h-6 rounded-ae-md bg-tonal-surface hover:bg-status-danger-bg text-chrome-muted hover:text-status-danger-fg flex items-center justify-center transition-colors z-chromeOverlay"
    >
      <X className="w-3.5 h-3.5" />
    </button>
  );
};

export const FocusTimerCard: React.FC<{ editing: boolean; onHide: () => void }> = React.memo(
  ({ editing, onHide }) => {
    const { t } = useI18n();
    const { focusTimer, toggleFocusTimer, resetFocusTimer, setFocusTimerPreset } = useFocusTimer();

    return (
      <article className="relative rounded-ae-2xl bg-tonal-surface-low p-4 flex flex-col justify-between gap-4">
        <BentoHideOverlayButton
          editing={editing}
          label={t('bento.hideWidget')}
          onHide={onHide}
        />
        <div className="flex items-center justify-between gap-2 pe-6">
          <div className="flex items-center gap-2 min-w-0">
            <Timer className="w-4 h-4 text-tonal-teal shrink-0" />
            <h3 className="text-subhead font-semibold text-chrome truncate">
              {t('bento.focusTitle')}
            </h3>
          </div>
          <div className="flex items-center gap-1 shrink-0">
            {[15, 25, 45].map((mins) => (
              <button
                key={mins}
                type="button"
                onClick={() => setFocusTimerPreset(mins)}
                className={`px-1.5 py-0.5 rounded-ae-sm text-micro font-mono tabular-nums transition-colors ${
                  focusTimer.presetMinutes === mins
                    ? 'bg-tonal-surface-high text-tonal-indigo font-semibold'
                    : 'text-chrome-muted hover:text-chrome hover:bg-tonal-surface'
                }`}
              >
                {mins}m
              </button>
            ))}
          </div>
        </div>

        <div className="py-5 px-2 border-y border-[var(--aether-border)] text-center space-y-1">
          <div className="font-mono text-display font-bold tracking-tight tabular-nums text-tonal-indigo leading-none">
            {formatCountdown(focusTimer.secondsLeft)}
          </div>
          <div className="text-caption text-chrome-muted">
            {focusTimer.running ? t('bento.focusActive') : t('bento.focusSessionSubtitle')}
          </div>
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={toggleFocusTimer}
            className="flex-1 h-10 rounded-ae-lg bg-tonal-indigo text-tonal-on-indigo hover:opacity-95 text-body font-semibold inline-flex items-center justify-center gap-2 transition-opacity"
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
            className="w-10 h-10 rounded-ae-lg bg-tonal-surface hover:bg-tonal-surface-high text-chrome-secondary flex items-center justify-center transition-colors shrink-0"
          >
            <RotateCcw className="w-3.5 h-3.5" />
          </button>
        </div>
      </article>
    );
  }
);
FocusTimerCard.displayName = 'FocusTimerCard';

export const DailyBriefCard: React.FC<{
  editing: boolean;
  onHide: () => void;
  onOpenAi: (prompt?: string) => void;
}> = React.memo(({ editing, onHide, onOpenAi }) => {
  const { t } = useI18n();
  const api = useApi();
  const { activeWorkspace } = useWorkspaceSummary();
  const openCount = useWorkspaceTabsCount();
  const [readingItems, setReadingItems] = useState<ReadingListItem[]>([]);
  const reqSeqRef = useRef(0);

  const refreshReadingList = useCallback(() => {
    const seq = ++reqSeqRef.current;
    api.readingList
      .list()
      .then((items) => {
        if (reqSeqRef.current === seq && Array.isArray(items)) {
          setReadingItems(items.filter((x) => !x.isRead));
        }
      })
      .catch((err) => {
        logIgnoredError('NtpBentoGrid.readingList', err);
      });
  }, [api]);

  useEffect(() => {
    refreshReadingList();
    const onFocus = () => refreshReadingList();
    const onReadingUpdated = () => refreshReadingList();
    window.addEventListener('focus', onFocus);
    window.addEventListener('aether:reading-list-updated', onReadingUpdated);
    return () => {
      reqSeqRef.current += 1;
      window.removeEventListener('focus', onFocus);
      window.removeEventListener('aether:reading-list-updated', onReadingUpdated);
    };
  }, [refreshReadingList]);

  const topHeadline = readingItems[0]?.title;
  const wsName = getLocalizedWorkspaceName(activeWorkspace, t);

  return (
    <article className="relative rounded-ae-2xl bg-tonal-surface-low p-4 flex flex-col justify-between gap-3">
      <BentoHideOverlayButton
        editing={editing}
        label={t('bento.hideWidget')}
        onHide={onHide}
      />
      <div className="flex items-center justify-between gap-2 pe-6">
        <div className="flex items-center gap-2 min-w-0">
          <BookOpen className="w-4 h-4 text-tonal-teal shrink-0" />
          <h3 className="text-subhead font-semibold text-chrome truncate">
            {t('bento.briefTitle')}
          </h3>
        </div>
      </div>

      <div className="flex-1 flex flex-col divide-y divide-[var(--aether-border)]">
        <div className="py-2.5 first:pt-1 space-y-0.5">
          <div className="text-micro font-medium text-tonal-teal">
            {t('bento.briefWorkspaceEyebrow')}
          </div>
          <p className="text-caption text-chrome-secondary leading-snug truncate">
            {t('bento.briefWorkspaceSummary', {
              workspace: wsName,
              count: String(openCount),
            })}
          </p>
        </div>

        <div className="py-2.5 space-y-0.5">
          <div className="text-micro font-medium text-chrome-muted">
            {t('bento.briefReadingEyebrow')}
          </div>
          <p className="text-caption text-chrome-secondary leading-snug line-clamp-2">
            {topHeadline ? topHeadline : t('bento.briefReadingEmpty')}
          </p>
        </div>

        <button
          type="button"
          onClick={() => onOpenAi(t('palette.aiSynthesizeTabs'))}
          className="w-full text-start py-2.5 last:pb-1 -mx-2 px-2 rounded-ae-md hover:bg-tonal-surface space-y-0.5 transition-colors"
        >
          <div className="text-micro font-medium text-tonal-indigo">
            {t('bento.briefAiEyebrow')}
          </div>
          <div className="flex items-center justify-between gap-2 text-caption font-semibold text-chrome">
            <span className="truncate">{t('bento.briefAskAi')}</span>
            <Bot className="w-3.5 h-3.5 text-tonal-indigo shrink-0" />
          </div>
        </button>
      </div>
    </article>
  );
});
DailyBriefCard.displayName = 'DailyBriefCard';

export const QuickTasksCard: React.FC<{ editing: boolean; onHide: () => void }> = React.memo(
  ({ editing, onHide }) => {
    const { t } = useI18n();
    const [tasks, setTasks] = useState<QuickTaskItem[]>(() => loadTasks());
    const [draft, setDraft] = useState('');

    useEffect(() => {
      const onStorage = (e: StorageEvent) => {
        if (e.key === BENTO_TASKS_KEY || e.key === null) {
          setTasks(loadTasks());
        }
      };
      window.addEventListener('storage', onStorage);
      return () => {
        window.removeEventListener('storage', onStorage);
      };
    }, []);

    const doneCount = useMemo(() => tasks.filter((item) => item.done).length, [tasks]);

    const handleAdd = useCallback(
      (e: React.FormEvent) => {
        e.preventDefault();
        const trimmed = draft.trim();
        if (!trimmed) return;
        setTasks((prev) => {
          const next = [
            {
              id: `task-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
              text: trimmed,
              done: false,
            },
            ...prev.slice(0, MAX_TASKS - 1),
          ];
          saveTasks(next);
          return next;
        });
        setDraft('');
      },
      [draft]
    );

    const toggleTask = useCallback((id: string) => {
      setTasks((prev) => {
        const next = prev.map((item) => (item.id === id ? { ...item, done: !item.done } : item));
        saveTasks(next);
        return next;
      });
    }, []);

    const removeTask = useCallback((id: string) => {
      setTasks((prev) => {
        const next = prev.filter((item) => item.id !== id);
        saveTasks(next);
        return next;
      });
    }, []);

    return (
      <article className="relative rounded-ae-2xl bg-tonal-surface-low p-4 flex flex-col justify-between gap-3">
        <BentoHideOverlayButton
          editing={editing}
          label={t('bento.hideWidget')}
          onHide={onHide}
        />
        <div className="flex items-center justify-between gap-2 pe-6">
          <div className="flex items-center gap-2 min-w-0">
            <CheckCircle2 className="w-4 h-4 text-tonal-indigo shrink-0" />
            <h3 className="text-subhead font-semibold text-chrome truncate">
              {t('bento.tasksTitle')}
            </h3>
          </div>
          <span className="font-mono text-micro tabular-nums text-chrome-muted shrink-0">
            {t('bento.tasksDoneCount', {
              done: String(doneCount),
              total: String(tasks.length),
            })}
          </span>
        </div>

        <div className="flex-1 min-h-[104px] max-h-[144px] overflow-y-auto divide-y divide-[var(--aether-border)] pe-0.5">
          {tasks.length === 0 ? (
            <div className="h-full min-h-[96px] flex items-center justify-center px-3 text-caption text-chrome-muted text-center">
              {t('bento.tasksEmpty')}
            </div>
          ) : (
            tasks.map((item) => (
              <div
                key={item.id}
                className="group flex items-center justify-between gap-2.5 px-1.5 py-2 hover:bg-tonal-surface/70 rounded-ae-sm transition-colors"
              >
                <button
                  type="button"
                  onClick={() => toggleTask(item.id)}
                  className="flex items-center gap-2.5 min-w-0 flex-1 text-start"
                >
                  <span
                    className={`w-[18px] h-[18px] rounded-ae-pill border flex items-center justify-center shrink-0 transition-colors ${
                      item.done
                        ? 'bg-tonal-indigo border-[var(--aether-tonal-indigo)] text-tonal-on-indigo'
                        : 'border-chrome-strong bg-transparent'
                    }`}
                  >
                    {item.done && <Check className="w-2.5 h-2.5" />}
                  </span>
                  <span
                    className={`text-caption leading-snug truncate ${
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
                  className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs opacity-0 group-hover:opacity-100 focus:opacity-100 text-chrome-muted hover:text-status-danger-fg transition-opacity shrink-0"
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
            className="flex-1 min-w-0 h-9 px-3 rounded-ae-lg bg-tonal-surface border border-transparent focus:border-accent text-caption text-chrome placeholder:text-chrome-muted focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 transition-colors"
          />
          <button
            type="submit"
            aria-label={t('bento.tasksAdd')}
            className="w-9 h-9 rounded-ae-lg bg-tonal-surface hover:bg-tonal-surface-high text-chrome-secondary flex items-center justify-center transition-colors shrink-0"
          >
            <Plus className="w-4 h-4" />
          </button>
        </form>
      </article>
    );
  }
);
QuickTasksCard.displayName = 'QuickTasksCard';

export const ContinueBrowsingCard: React.FC<{
  editing: boolean;
  recentHistory: HistoryEntry[];
  closedTabsCount: number;
  onHide: () => void;
  onOpenUrl: (url: string) => void;
  onReopenClosed: () => void;
}> = React.memo(
  ({ editing, recentHistory, closedTabsCount, onHide, onOpenUrl, onReopenClosed }) => {
    const { t } = useI18n();
    const { workspaceTabs } = useTabsList();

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
      <article className="relative rounded-ae-2xl bg-tonal-surface-low p-4 flex flex-col justify-between gap-3.5 md:col-span-2">
        <BentoHideOverlayButton
          editing={editing}
          label={t('bento.hideWidget')}
          onHide={onHide}
        />
        <div className="flex items-center justify-between gap-2 pe-6">
          <div className="flex items-center gap-2 min-w-0">
            <History className="w-4 h-4 text-tonal-indigo shrink-0" />
            <h3 className="text-subhead font-semibold text-chrome truncate">
              {t('bento.continueTitle')}
            </h3>
          </div>
          {closedTabsCount > 0 && (
            <button
              type="button"
              onClick={onReopenClosed}
              className="text-micro font-medium text-tonal-teal hover:underline shrink-0"
            >
              {t('bento.reopenLast')}
            </button>
          )}
        </div>

        {previewItems.length === 0 ? (
          <div className="py-6 text-caption text-chrome-muted text-center border-t border-[var(--aether-border)]">
            {t('bento.continueEmpty')}
          </div>
        ) : (
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-2 border-t border-[var(--aether-border)]">
            {previewItems.map((item) => {
              const host = getHostname(item.url) || item.url;
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => onOpenUrl(item.url)}
                  className="flex items-center gap-3 rounded-ae-lg hover:bg-tonal-surface p-2 -mx-2 text-start transition-colors"
                >
                  <div className="w-12 h-11 rounded-ae-md bg-tonal-surface flex items-center justify-center shrink-0">
                    {isSafeChromeImageSrc(item.favicon) ? (
                      <img
                        src={item.favicon}
                        alt=""
                        className="w-5 h-5 rounded-ae-xs object-contain"
                      />
                    ) : (
                      <Globe className="w-5 h-5 text-tonal-indigo" />
                    )}
                  </div>
                  <div className="min-w-0 flex-1 space-y-0.5">
                    <div className="font-mono text-micro text-tonal-teal truncate">
                      {host}
                    </div>
                    <div className="text-body font-semibold text-chrome truncate">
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

export const PrivacyPerfCard: React.FC<{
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
    <article className="relative rounded-ae-2xl bg-tonal-surface-low p-4 flex flex-col justify-between gap-3.5">
      <BentoHideOverlayButton
        editing={editing}
        label={t('bento.hideWidget')}
        onHide={onHide}
      />
      <div className="flex items-center justify-between gap-2 pe-6">
        <div className="flex items-center gap-2 min-w-0">
          <ShieldCheck className="w-4 h-4 text-tonal-teal shrink-0" />
          <h3 className="text-subhead font-semibold text-chrome truncate">
            {t('bento.privacyTitle')}
          </h3>
        </div>
        <button
          type="button"
          onClick={onOpenTunnel}
          className={`px-2 py-0.5 rounded-ae-md text-micro font-semibold shrink-0 transition-colors ${
            tunnelConnected
              ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
              : 'bg-tonal-surface text-chrome-muted hover:text-chrome'
          }`}
        >
          {t('bento.tunnelBadge')}
        </button>
      </div>

      <div className="grid grid-cols-2 divide-x rtl:divide-x-reverse divide-[var(--aether-border)] border-t border-[var(--aether-border)] pt-3">
        <div className="pe-3 flex flex-col justify-between gap-1.5">
          <div className="font-display text-display font-bold tabular-nums text-tonal-teal leading-none">
            {totalBlocked}
          </div>
          <div className="text-micro text-chrome-muted leading-snug">
            {t('bento.trackersBlocked')}
          </div>
        </div>
        <div className="ps-3 flex flex-col justify-between gap-1.5">
          <div className="font-display text-display font-bold tabular-nums text-tonal-indigo leading-none">
            {formattedRam}
          </div>
          <div className="text-micro text-chrome-muted leading-snug">
            {t('bento.ramSaved')}
          </div>
        </div>
      </div>
    </article>
  );
});
PrivacyPerfCard.displayName = 'PrivacyPerfCard';
