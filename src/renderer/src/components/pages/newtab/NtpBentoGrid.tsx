import React, { useCallback, useEffect, useState } from 'react';
import { RotateCcw, SlidersHorizontal } from 'lucide-react';
import type { HistoryEntry } from '@shared/types';
import { useI18n } from '../../../i18n';
import {
  BENTO_PREFS_KEY,
  loadBentoPrefs,
  saveBentoPrefs,
  type BentoPrefs,
  type BentoWidgetId,
} from './bento/bentoStorage';
import {
  ContinueBrowsingCard,
  DailyBriefCard,
  FocusTimerCard,
  PrivacyPerfCard,
  QuickTasksCard,
} from './bento/BentoCards';

export interface NtpBentoGridProps {
  isPrivateMode: boolean;
  recentHistory: HistoryEntry[];
  closedTabsCount: number;
  editing?: boolean;
  onToggleEditing?: (next?: boolean) => void;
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
    const handleToggleEditing = useCallback(() => {
      if (onToggleEditing) {
        onToggleEditing();
      } else {
        setInternalEditing((v) => !v);
      }
    }, [onToggleEditing]);

    useEffect(() => {
      const onStorage = (e: StorageEvent) => {
        if (e.key === BENTO_PREFS_KEY || e.key === null) {
          setPrefs(loadBentoPrefs());
        }
      };
      window.addEventListener('storage', onStorage);
      return () => {
        window.removeEventListener('storage', onStorage);
      };
    }, []);

    const hideWidget = useCallback(
      (id: BentoWidgetId) => {
        setPrefs((prev) => {
          if (prev.hiddenIds.includes(id)) return prev;
          const next = { hiddenIds: [...prev.hiddenIds, id] };
          if (!isPrivateMode) saveBentoPrefs(next);
          return next;
        });
      },
      [isPrivateMode]
    );

    const toggleWidget = useCallback(
      (id: BentoWidgetId) => {
        setPrefs((prev) => {
          const isHidden = prev.hiddenIds.includes(id);
          const next = {
            hiddenIds: isHidden
              ? prev.hiddenIds.filter((item) => item !== id)
              : [...prev.hiddenIds, id],
          };
          if (!isPrivateMode) saveBentoPrefs(next);
          return next;
        });
      },
      [isPrivateMode]
    );

    const hideFocus = useCallback(() => hideWidget('focus'), [hideWidget]);
    const hideBrief = useCallback(() => hideWidget('brief'), [hideWidget]);
    const hideTasks = useCallback(() => hideWidget('tasks'), [hideWidget]);
    const hideContinue = useCallback(() => hideWidget('continue'), [hideWidget]);
    const hidePrivacy = useCallback(() => hideWidget('privacy'), [hideWidget]);

    const restoreAll = useCallback(() => {
      const next: BentoPrefs = { hiddenIds: [] };
      setPrefs(next);
      if (!isPrivateMode) saveBentoPrefs(next);
      if (onToggleEditing) {
        onToggleEditing(false);
      } else {
        setInternalEditing(false);
      }
    }, [isPrivateMode, onToggleEditing]);

    if (isPrivateMode) return null;

    const isVisible = (id: BentoWidgetId) => !prefs.hiddenIds.includes(id);
    const widgetOptions: Array<{ id: BentoWidgetId; label: string }> = [
      { id: 'focus', label: t('bento.focusTitle') },
      { id: 'tasks', label: t('bento.tasksTitle') },
      { id: 'privacy', label: t('bento.privacyTitle') },
      { id: 'brief', label: t('bento.briefTitle') },
      { id: 'continue', label: t('bento.continueTitle') },
    ];
    const showRestoreBtn = prefs.hiddenIds.length > 0 && (!hideToolbar || editing);

    return (
      <section aria-label={t('bento.dashboardLabel')} className="w-full space-y-3.5">
        {(!hideToolbar || showRestoreBtn || editing) && (
          <div className="flex flex-wrap items-center justify-between gap-2">
            {editing ? (
              <div className="flex flex-wrap items-center gap-1.5">
                {widgetOptions.map((opt) => {
                  const visible = isVisible(opt.id);
                  return (
                    <button
                      key={opt.id}
                      type="button"
                      aria-pressed={visible}
                      onClick={() => toggleWidget(opt.id)}
                      className={`h-8 px-2.5 rounded-ae-md text-caption font-medium transition-colors ${
                        visible
                          ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
                          : 'bg-tonal-surface-low text-chrome-muted hover:bg-tonal-surface hover:text-chrome'
                      }`}
                    >
                      {opt.label}
                    </button>
                  );
                })}
              </div>
            ) : (
              <div />
            )}
            <div className="flex items-center gap-2 ms-auto">
              {showRestoreBtn && (
                <button
                  type="button"
                  onClick={restoreAll}
                  className="h-8 px-3 rounded-ae-md bg-tonal-surface-low hover:bg-tonal-surface text-caption font-medium text-tonal-teal inline-flex items-center gap-1.5 transition-colors"
                >
                  <RotateCcw className="w-3.5 h-3.5" />
                  <span>{t('bento.restoreAll')}</span>
                </button>
              )}
              {!hideToolbar && (
                <button
                  type="button"
                  onClick={handleToggleEditing}
                  className={`h-8 px-3 rounded-ae-md text-caption font-medium inline-flex items-center gap-1.5 transition-colors ${
                    editing
                      ? 'bg-tonal-indigo text-tonal-on-indigo'
                      : 'bg-tonal-surface-low hover:bg-tonal-surface text-chrome-secondary'
                  }`}
                >
                  <SlidersHorizontal className="w-3.5 h-3.5" />
                  <span>{editing ? t('bento.doneEditing') : t('bento.customize')}</span>
                </button>
              )}
            </div>
          </div>
        )}

        <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-3 items-stretch">
          {isVisible('focus') && <FocusTimerCard editing={editing} onHide={hideFocus} />}
          {isVisible('brief') && (
            <DailyBriefCard editing={editing} onHide={hideBrief} onOpenAi={onOpenAi} />
          )}
          {isVisible('tasks') && <QuickTasksCard editing={editing} onHide={hideTasks} />}
          {isVisible('continue') && (
            <ContinueBrowsingCard
              editing={editing}
              recentHistory={recentHistory}
              closedTabsCount={closedTabsCount}
              onHide={hideContinue}
              onOpenUrl={onOpenUrl}
              onReopenClosed={onReopenClosed}
            />
          )}
          {isVisible('privacy') && (
            <PrivacyPerfCard editing={editing} onHide={hidePrivacy} onOpenTunnel={onOpenTunnel} />
          )}
        </div>
      </section>
    );
  }
);
NtpBentoGrid.displayName = 'NtpBentoGrid';
