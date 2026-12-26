import React, { useCallback, useEffect, useRef, useState } from 'react';
import { Archive, FolderPlus, RotateCcw } from 'lucide-react';
import type { ClosedTabEntry, Tab, TabGroupColor } from '@shared/types';
import { useApi, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { getDisplayTabTitle, isSafeNavigationUrl } from '../../../utils/format';
import { getGroupColorHex } from '../../../utils/theme';
import { GROUP_COLOR_I18N_KEYS } from '../../../utils/workspace';
import { SiteFavicon } from '../SiteFavicon';

const QUICK_GROUP_COLORS: TabGroupColor[] = [
  'indigo',
  'emerald',
  'amber',
  'rose',
  'cyan',
  'violet',
];

interface VerticalTodayArchiveProps {
  essentialsAndTodayEnabled: boolean;
  todayAutoArchiveHours: number;
  activeWorkspaceId: string;
  todayTabCount: number;
  activeTab?: Tab | null;
}

export const VerticalTodayArchive: React.FC<VerticalTodayArchiveProps> = React.memo(
  ({
    essentialsAndTodayEnabled,
    todayAutoArchiveHours,
    activeWorkspaceId,
    todayTabCount,
    activeTab = null,
  }) => {
    const api = useApi();
    const { showToast } = useToast();
    const { t } = useI18n();
    const groupInputRef = useRef<HTMLInputElement>(null);
    const archiveSeqRef = useRef(0);
    const mountedRef = useRef(true);

    useEffect(() => {
      mountedRef.current = true;
      return () => {
        mountedRef.current = false;
        archiveSeqRef.current += 1;
      };
    }, []);

    const [archivedDrawerOpen, setArchivedDrawerOpen] = useState(false);
    const [archivedEntries, setArchivedEntries] = useState<ClosedTabEntry[]>([]);
    const [newGroupOpen, setNewGroupOpen] = useState(false);
    const [groupNameDraft, setGroupNameDraft] = useState('');
    const [groupColor, setGroupColor] = useState<TabGroupColor>('indigo');

    const handleToggleArchivedDrawer = useCallback(async () => {
      const nextOpen = !archivedDrawerOpen;
      setArchivedDrawerOpen(nextOpen);
      const seq = ++archiveSeqRef.current;
      if (nextOpen) {
        setNewGroupOpen(false);
        const wsSnapshot = activeWorkspaceId;
        try {
          const closed = await api.tabs.getClosed();
          if (!mountedRef.current || archiveSeqRef.current !== seq) return;
          setArchivedEntries(
            closed.filter((entry) => entry.workspaceId === wsSnapshot)
          );
        } catch {
          if (!mountedRef.current || archiveSeqRef.current !== seq) return;
          setArchivedEntries([]);
        }
      }
    }, [archivedDrawerOpen, api, activeWorkspaceId]);

    const handleToggleNewGroup = useCallback(() => {
      setNewGroupOpen((prev) => {
        const next = !prev;
        if (next) {
          setArchivedDrawerOpen(false);
          window.requestAnimationFrame(() => groupInputRef.current?.focus());
        }
        return next;
      });
    }, []);

    const handleCreateGroup = useCallback(
      async (e: React.FormEvent) => {
        e.preventDefault();
        const trimmed = groupNameDraft.trim();
        if (!trimmed) return;
        try {
          const created = await api.groups.create(trimmed, groupColor, activeWorkspaceId);
          if (
            created?.id &&
            activeTab &&
            !activeTab.isPinned &&
            activeTab.workspaceId === activeWorkspaceId
          ) {
            await api.tabs.setGroup(activeTab.id, created.id);
          }
          setGroupNameDraft('');
          setNewGroupOpen(false);
        } catch {
          showToast(t('common.actionFailed'), 'error');
        }
      },
      [activeTab, activeWorkspaceId, api, groupColor, groupNameDraft, showToast, t]
    );

    const handleArchiveToday = useCallback(async () => {
      const seq = ++archiveSeqRef.current;
      const wsSnapshot = activeWorkspaceId;
      try {
        const count = (await api.tabs.archiveToday?.(todayAutoArchiveHours)) ?? 0;
        if (!mountedRef.current || archiveSeqRef.current !== seq) return;
        showToast(t('spaces.archivedToast', { count }), count > 0 ? 'success' : 'info');
        if (archivedDrawerOpen) {
          const closed = await api.tabs.getClosed();
          if (!mountedRef.current || archiveSeqRef.current !== seq) return;
          setArchivedEntries(closed.filter((entry) => entry.workspaceId === wsSnapshot));
        }
      } catch {
        if (mountedRef.current && archiveSeqRef.current === seq) {
          showToast(t('common.actionFailed'), 'error');
        }
      }
    }, [api, todayAutoArchiveHours, showToast, t, archivedDrawerOpen, activeWorkspaceId]);

    return (
      <>
        <div className="flex items-center justify-between gap-1 px-1 pt-0.5 pb-0.5">
          <span className="aether-sidebar-eyebrow truncate">
            {essentialsAndTodayEnabled ? t('spaces.today') : t('shell.openTabsHeading')}
          </span>
          <div className="flex items-center gap-0.5 shrink-0">
            <button
              type="button"
              data-new-group-trigger="true"
              aria-expanded={newGroupOpen}
              aria-label={t('tabs.newGroup')}
              title={t('tabs.newGroup')}
              onClick={handleToggleNewGroup}
              className={`btn-ghost w-6 h-6 rounded-ae-sm transition-[background-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.92] ${
                newGroupOpen
                  ? 'bg-accent-soft text-accent'
                  : 'text-chrome-muted hover:text-chrome'
              }`}
            >
              <FolderPlus className="w-3.5 h-3.5" strokeWidth={1.75} />
            </button>
            {essentialsAndTodayEnabled && (
              <button
                type="button"
                aria-label={t('spaces.archiveToday')}
                title={t('spaces.archiveToday')}
                onClick={() => void handleArchiveToday()}
                className="btn-ghost w-6 h-6 rounded-ae-sm text-chrome-muted hover:text-chrome transition-[background-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.92]"
              >
                <Archive className="w-3.5 h-3.5" strokeWidth={1.75} />
              </button>
            )}
            <button
              type="button"
              aria-expanded={archivedDrawerOpen}
              aria-label={`${essentialsAndTodayEnabled ? t('spaces.today') : t('tabs.recentlyClosed')} · ${t('tabs.reopenClosed')}`}
              title={t('tabs.reopenClosed')}
              onClick={() => void handleToggleArchivedDrawer()}
              className={`btn-ghost w-6 h-6 rounded-ae-sm transition-[background-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.92] ${
                archivedDrawerOpen
                  ? 'bg-accent-soft text-accent'
                  : 'text-chrome-muted hover:text-chrome'
              }`}
            >
              <RotateCcw className="w-3.5 h-3.5" strokeWidth={1.75} />
            </button>
            <span className="font-mono text-micro font-medium tabular-nums text-chrome-muted px-1">
              {todayTabCount}
            </span>
          </div>
        </div>

        {newGroupOpen && (
          <form
            data-new-group-form="true"
            onSubmit={(e) => void handleCreateGroup(e)}
            onKeyDown={(e) => {
              if (e.key === 'Escape') {
                e.stopPropagation();
                setNewGroupOpen(false);
              }
            }}
            className="mx-0.5 mb-1.5 p-2 rounded-ae-xl bg-tonal-surface border border-chrome space-y-2"
          >
            <input
              ref={groupInputRef}
              type="text"
              value={groupNameDraft}
              onChange={(e) => setGroupNameDraft(e.target.value)}
              placeholder={t('tabs.groupNamePlaceholder')}
              aria-label={t('tabs.groupNamePlaceholder')}
              className="w-full h-7 px-2 rounded-ae-md bg-chrome-input border border-chrome text-caption text-chrome focus-visible:outline-none placeholder:text-chrome-muted focus:border-accent"
            />
            <div className="flex items-center justify-between gap-1.5">
              <div className="flex items-center gap-1.5">
                {QUICK_GROUP_COLORS.map((color) => {
                  const label = t(GROUP_COLOR_I18N_KEYS[color]);
                  const isSelected = groupColor === color;
                  return (
                    <button
                      key={color}
                      type="button"
                      aria-label={label}
                      aria-pressed={isSelected}
                      title={label}
                      onClick={() => setGroupColor(color)}
                      className={`w-3.5 h-3.5 rounded-full transition-transform ${
                        isSelected
                          ? 'ring-2 ring-offset-1 ring-offset-[var(--aether-tonal-surface)] ring-[var(--aether-text)] scale-110'
                          : 'hover:scale-110'
                      }`}
                      style={{ backgroundColor: getGroupColorHex(color) }}
                    />
                  );
                })}
              </div>
              <div className="flex items-center gap-1 shrink-0">
                <button
                  type="button"
                  onClick={() => setNewGroupOpen(false)}
                  className="btn-ghost px-1.5 h-6 rounded-ae-sm text-caption font-medium text-chrome-muted hover:text-chrome"
                >
                  {t('common.cancel')}
                </button>
                <button
                  type="submit"
                  disabled={!groupNameDraft.trim()}
                  className="px-2 h-6 rounded-ae-sm bg-tonal-indigo text-tonal-on-indigo text-caption font-semibold hover:bg-tonal-indigo-hover disabled:opacity-45 transition-colors duration-ae-micro ease-ae-out"
                >
                  {t('common.save')}
                </button>
              </div>
            </div>
          </form>
        )}

        {archivedDrawerOpen && (
          <div
            data-today-archived-drawer="true"
            className="mx-0.5 mb-1.5 p-2 rounded-ae-xl bg-tonal-surface border border-chrome space-y-1.5"
          >
            <div className="flex items-center justify-between">
              <span className="aether-sidebar-eyebrow">{t('tabs.recentlyClosed')}</span>
              <span className="font-mono text-micro tabular-nums text-chrome-muted">
                {archivedEntries.length}
              </span>
            </div>
            {archivedEntries.length === 0 ? (
              <p className="text-caption text-chrome-muted py-1">{t('tabs.noClosedTabs')}</p>
            ) : (
              <div className="space-y-0.5 max-h-32 overflow-y-auto">
                {archivedEntries.slice(0, 8).map((entry, idx) => {
                  const displayTitle = getDisplayTabTitle(entry, t);
                  return (
                    <button
                      key={`${entry.url}-${entry.closedAt}-${idx}`}
                      type="button"
                      onClick={() => {
                        if (!isSafeNavigationUrl(entry.url)) return;
                        void api.tabs
                          .create({
                            url: entry.url,
                            workspaceId: entry.workspaceId,
                            activate: true,
                          })
                          .catch(() => showToast(t('common.actionFailed'), 'error'));
                      }}
                      className="w-full flex items-center gap-2 px-1.5 py-1 rounded-ae-md text-micro text-start text-chrome-secondary hover:text-chrome hover:bg-chrome-hover transition-colors duration-ae-micro ease-ae-out"
                    >
                      <SiteFavicon
                        src={entry.favicon}
                        url={entry.url}
                        title={displayTitle}
                        size="xs"
                        framed
                      />
                      <span className="truncate flex-1">{displayTitle}</span>
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        )}
      </>
    );
  }
);
VerticalTodayArchive.displayName = 'VerticalTodayArchive';
