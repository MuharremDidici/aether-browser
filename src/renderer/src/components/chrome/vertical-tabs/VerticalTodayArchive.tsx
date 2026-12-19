import React, { useCallback, useState } from 'react';
import { Archive, RotateCcw } from 'lucide-react';
import type { ClosedTabEntry } from '@shared/types';
import { useApi, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { SiteFavicon } from '../SiteFavicon';

interface VerticalTodayArchiveProps {
  essentialsAndTodayEnabled: boolean;
  todayAutoArchiveHours: number;
  activeWorkspaceId: string;
  baseTabCount: number;
}

export const VerticalTodayArchive: React.FC<VerticalTodayArchiveProps> = React.memo(
  ({
    essentialsAndTodayEnabled,
    todayAutoArchiveHours,
    activeWorkspaceId,
    baseTabCount,
  }) => {
    const api = useApi();
    const { showToast } = useToast();
    const { t } = useI18n();
    const [archivedDrawerOpen, setArchivedDrawerOpen] = useState(false);
    const [archivedEntries, setArchivedEntries] = useState<ClosedTabEntry[]>([]);

    const handleToggleArchivedDrawer = useCallback(async () => {
      const nextOpen = !archivedDrawerOpen;
      setArchivedDrawerOpen(nextOpen);
      if (nextOpen) {
        try {
          const closed = await api.tabs.getClosed();
          setArchivedEntries(
            closed.filter((entry) => entry.workspaceId === activeWorkspaceId)
          );
        } catch {
          setArchivedEntries([]);
        }
      }
    }, [archivedDrawerOpen, api, activeWorkspaceId]);

    const handleArchiveToday = useCallback(async () => {
      try {
        const count = (await api.tabs.archiveToday?.(todayAutoArchiveHours)) ?? 0;
        showToast(t('spaces.archivedToast', { count }), count > 0 ? 'success' : 'info');
        if (archivedDrawerOpen) {
          const closed = await api.tabs.getClosed();
          setArchivedEntries(closed.filter((entry) => entry.workspaceId === activeWorkspaceId));
        }
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    }, [api, todayAutoArchiveHours, showToast, t, archivedDrawerOpen, activeWorkspaceId]);

    return (
      <>
        <div className="flex items-center justify-between px-1.5 pb-1">
          <span className="text-[11px] font-semibold tracking-wider text-chrome-muted uppercase">
            {essentialsAndTodayEnabled ? t('spaces.today') : t('shell.openTabsHeading')}
          </span>
          <div className="flex items-center gap-1">
            {essentialsAndTodayEnabled && (
              <>
                <button
                  type="button"
                  aria-label={t('spaces.archiveToday')}
                  title={t('spaces.archiveToday')}
                  onClick={() => void handleArchiveToday()}
                  className="btn-ghost px-1.5 h-5 rounded text-[11px] text-chrome-muted hover:text-chrome gap-1"
                >
                  <Archive className="w-3 h-3" />
                </button>
                <button
                  type="button"
                  aria-expanded={archivedDrawerOpen}
                  aria-label={`${t('spaces.today')} · ${t('tabs.reopenClosed')}`}
                  title={t('tabs.reopenClosed')}
                  onClick={() => void handleToggleArchivedDrawer()}
                  className={`btn-ghost px-1.5 h-5 rounded text-[11px] ${
                    archivedDrawerOpen
                      ? 'bg-accent-soft text-accent'
                      : 'text-chrome-muted hover:text-chrome'
                  }`}
                >
                  <RotateCcw className="w-3 h-3" />
                </button>
              </>
            )}
            <span className="font-mono text-[11px] tabular-nums text-chrome-muted">
              {baseTabCount}
            </span>
          </div>
        </div>

        {archivedDrawerOpen && (
          <div
            data-today-archived-drawer="true"
            className="mx-1 mb-2 p-2 rounded-xl bg-[var(--aether-tonal-surface)] border border-chrome space-y-1"
          >
            <div className="flex items-center justify-between text-[11px] font-semibold text-chrome-muted uppercase">
              <span>{t('tabs.reopenClosed')}</span>
              <span className="font-mono tabular-nums">{archivedEntries.length}</span>
            </div>
            {archivedEntries.length === 0 ? (
              <p className="text-[11px] text-chrome-muted py-1">{t('tabs.noFilterMatches')}</p>
            ) : (
              <div className="space-y-1 max-h-32 overflow-y-auto">
                {archivedEntries.slice(0, 8).map((entry, idx) => (
                  <button
                    key={`${entry.url}-${entry.closedAt}-${idx}`}
                    type="button"
                    onClick={() =>
                      void api.tabs.create({
                        url: entry.url,
                        workspaceId: entry.workspaceId,
                        activate: true,
                      })
                    }
                    className="w-full flex items-center gap-1.5 px-1.5 py-1 rounded-md text-[11px] text-left text-chrome-secondary hover:text-chrome hover:bg-chrome-hover"
                  >
                    <SiteFavicon
                      src={entry.favicon}
                      className="w-3 h-3 rounded-sm object-contain shrink-0"
                    />
                    <span className="truncate flex-1">{entry.title || entry.url}</span>
                  </button>
                ))}
              </div>
            )}
          </div>
        )}
      </>
    );
  }
);
VerticalTodayArchive.displayName = 'VerticalTodayArchive';
