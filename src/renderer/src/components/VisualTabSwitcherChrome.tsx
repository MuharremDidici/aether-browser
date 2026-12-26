import React from 'react';
import { Kanban, Layers, LayoutGrid, Moon, Search, Volume2, Wand2, X } from 'lucide-react';
import type { Tab, Workspace } from '@shared/types';
import { tl } from '../i18n';
import { getGroupColorVar } from '../utils/theme';
import { getLocalizedWorkspaceName } from './TabItem';

function isDocumentRtl(): boolean {
  return typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
}

export const VisualTabSwitcherHeader: React.FC<{
  totalTabs: number;
  columnCount: number;
  sleepingCount: number;
  filterQuery: string;
  viewMode: 'board' | 'grid';
  groupingBusy: boolean;
  searchInputRef: React.RefObject<HTMLInputElement | null>;
  viewTablistRef: React.RefObject<HTMLDivElement | null>;
  onChangeFilterQuery: (value: string) => void;
  onSwitchViewMode: (mode: 'board' | 'grid') => void;
  onSleepIdle: () => void;
  onAutoGroup: () => void;
  onClose: () => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}> = ({
  totalTabs,
  columnCount,
  sleepingCount,
  filterQuery,
  viewMode,
  groupingBusy,
  searchInputRef,
  viewTablistRef,
  onChangeFilterQuery,
  onSwitchViewMode,
  onSleepIdle,
  onAutoGroup,
  onClose,
  t,
}) => (
  <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2 px-5 py-2.5 border-b border-chrome shrink-0">
    <div className="flex items-center gap-2.5 shrink-0 min-w-0">
      <Layers className="w-4 h-4 text-accent shrink-0" />
      <div className="min-w-0">
        <div className="text-subhead font-semibold leading-tight">{t('tabsBoard.title')}</div>
        <div className="text-micro text-chrome-muted tabular-nums whitespace-nowrap">
          {t('tabsBoard.summary', {
            total: String(totalTabs),
            groups: String(columnCount),
            sleeping: String(sleepingCount),
          })}
        </div>
      </div>
    </div>

    <div className="flex-1 min-w-[140px] max-w-[240px] flex items-center gap-1.5 h-8 px-2.5 rounded-ae-lg bg-chrome-bg border border-chrome focus-within:border-accent">
      <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
      <input
        ref={searchInputRef}
        value={filterQuery}
        onChange={(e) => onChangeFilterQuery(e.target.value)}
        placeholder={t('switcher.filterPlaceholder')}
        aria-label={t('switcher.filterPlaceholder')}
        className="w-full bg-transparent text-caption text-chrome focus-visible:outline-none placeholder:text-chrome-muted"
      />
      {filterQuery && (
        <button
          type="button"
          aria-label={t('common.clear')}
          onClick={() => onChangeFilterQuery('')}
          className="w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-ae-xs text-chrome-muted hover:text-chrome"
        >
          <X className="w-3 h-3" />
        </button>
      )}
    </div>

    <div className="flex items-center gap-1.5 shrink-0">
      <div
        ref={viewTablistRef}
        role="tablist"
        aria-label={t('tabsBoard.title')}
        onKeyDown={(e) => {
          if (
            e.key !== 'ArrowLeft' &&
            e.key !== 'ArrowRight' &&
            e.key !== 'Home' &&
            e.key !== 'End'
          ) {
            return;
          }
          e.preventDefault();
          e.stopPropagation();
          const modes: ReadonlyArray<'board' | 'grid'> = ['board', 'grid'];
          let nextMode: 'board' | 'grid';
          if (e.key === 'Home') nextMode = 'board';
          else if (e.key === 'End') nextMode = 'grid';
          else {
            const visualDelta = e.key === 'ArrowRight' ? 1 : -1;
            const logicalDelta = isDocumentRtl() ? -visualDelta : visualDelta;
            const curIdx = modes.indexOf(viewMode);
            const nextIdx = Math.max(0, Math.min(modes.length - 1, curIdx + logicalDelta));
            nextMode = modes[nextIdx] ?? viewMode;
          }
          onSwitchViewMode(nextMode);
          e.currentTarget
            .querySelector<HTMLButtonElement>(`#aether-switcher-tab-${nextMode}`)
            ?.focus();
        }}
        className="inline-flex items-center p-0.5 rounded-ae-md bg-tonal-surface border border-chrome"
      >
        <button
          id="aether-switcher-tab-board"
          type="button"
          role="tab"
          aria-label={tl(t, 'tabsBoard.viewBoard', 'Board view')}
          aria-selected={viewMode === 'board'}
          aria-controls="aether-switcher-tabpanel-board"
          tabIndex={viewMode === 'board' ? 0 : -1}
          onClick={() => onSwitchViewMode('board')}
          title={tl(t, 'tabsBoard.viewBoard', 'Board view')}
          className={`h-6 px-2 rounded-ae-sm text-micro font-medium inline-flex items-center gap-1 transition-colors duration-ae-micro ease-ae-out ${
            viewMode === 'board'
              ? 'bg-tonal-surface-lowest text-chrome shadow-ae-rest'
              : 'text-chrome-muted hover:text-chrome'
          }`}
        >
          <Kanban className="w-3 h-3" />
          <span className="hidden lg:inline">{tl(t, 'tabsBoard.viewBoard', 'Board view')}</span>
        </button>
        <button
          id="aether-switcher-tab-grid"
          type="button"
          role="tab"
          aria-label={tl(t, 'tabsBoard.viewGrid', 'Grid view')}
          aria-selected={viewMode === 'grid'}
          aria-controls="aether-switcher-tabpanel-grid"
          tabIndex={viewMode === 'grid' ? 0 : -1}
          onClick={() => onSwitchViewMode('grid')}
          title={tl(t, 'tabsBoard.viewGrid', 'Grid view')}
          className={`h-6 px-2 rounded-ae-sm text-micro font-medium inline-flex items-center gap-1 transition-colors duration-ae-micro ease-ae-out ${
            viewMode === 'grid'
              ? 'bg-tonal-surface-lowest text-chrome shadow-ae-rest'
              : 'text-chrome-muted hover:text-chrome'
          }`}
        >
          <LayoutGrid className="w-3 h-3" />
          <span className="hidden lg:inline">{tl(t, 'tabsBoard.viewGrid', 'Grid view')}</span>
        </button>
      </div>

      <button
        type="button"
        onClick={onSleepIdle}
        className="hidden sm:inline-flex items-center gap-1.5 h-7 px-2.5 rounded-ae-md bg-tonal-teal-soft text-tonal-on-teal-soft hover:opacity-90 text-micro font-semibold whitespace-nowrap shrink-0 transition-opacity duration-ae-micro ease-ae-out"
      >
        <Moon className="w-3 h-3" />
        <span>{t('tabsBoard.sleepIdle')}</span>
      </button>

      <button
        type="button"
        disabled={groupingBusy}
        onClick={onAutoGroup}
        className="hidden md:inline-flex items-center gap-1.5 h-7 px-2.5 rounded-ae-md bg-accent text-accent-fg hover:opacity-95 disabled:opacity-60 text-micro font-semibold whitespace-nowrap shrink-0 transition-opacity duration-ae-micro ease-ae-out"
      >
        <Wand2 className="w-3 h-3" />
        <span>{t('tabsBoard.autoGroup')}</span>
      </button>

      <button
        type="button"
        aria-label={t('common.close')}
        onClick={onClose}
        className="btn-ghost w-7 h-7 shrink-0"
      >
        <X className="w-4 h-4" />
      </button>
    </div>
  </div>
);

export const VisualTabSwitcherFilters: React.FC<{
  tabs: Tab[];
  workspaces: Workspace[];
  scopeFilter: string;
  onSelectScope: (scope: string) => void;
  t: (key: string) => string;
}> = ({ tabs, workspaces, scopeFilter, onSelectScope, t }) => (
  <div className="flex items-center gap-1.5 px-5 py-2 border-b border-chrome bg-chrome-bg/50 overflow-x-auto no-scrollbar shrink-0">
    <button
      type="button"
      aria-pressed={scopeFilter === 'all'}
      onClick={() => onSelectScope('all')}
      className={`px-2.5 py-1 rounded-full text-micro font-medium border shrink-0 transition-colors ${
        scopeFilter === 'all'
          ? 'bg-accent text-[var(--aether-accent-fg)] border-transparent font-semibold'
          : 'bg-chrome-surface border-chrome text-chrome-secondary hover:text-chrome'
      }`}
    >
      {t('switcher.allWorkspaces')} ({tabs.length})
    </button>

    {workspaces.map((ws) => {
      const count = tabs.filter((tab) => tab.workspaceId === ws.id).length;
      if (count === 0) return null;
      const hex = getGroupColorVar(ws.color);
      const active = scopeFilter === ws.id;
      return (
        <button
          key={ws.id}
          type="button"
          aria-pressed={active}
          onClick={() => onSelectScope(ws.id)}
          className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full text-micro font-medium border shrink-0 transition-colors ${
            active
              ? 'bg-accent-soft border-accent text-accent font-semibold'
              : 'bg-chrome-surface border-chrome text-chrome-secondary hover:text-chrome'
          }`}
        >
          <span className="w-2 h-2 rounded-full" style={{ backgroundColor: hex }} />
          <span>{getLocalizedWorkspaceName(ws, t)}</span>
          <span className="text-chrome-muted tabular-nums">{count}</span>
        </button>
      );
    })}

    <button
      type="button"
      aria-pressed={scopeFilter === 'audible'}
      onClick={() => onSelectScope('audible')}
      className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-full text-micro font-medium border shrink-0 transition-colors ${
        scopeFilter === 'audible'
          ? 'bg-accent-soft border-accent text-accent font-semibold'
          : 'bg-chrome-surface border-chrome text-chrome-secondary hover:text-chrome'
      }`}
    >
      <Volume2 className="w-3 h-3 text-[var(--aether-success-fg)]" />
      <span>{t('switcher.audibleOnly')}</span>
    </button>

    <button
      type="button"
      aria-pressed={scopeFilter === 'sleeping'}
      onClick={() => onSelectScope('sleeping')}
      className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-full text-micro font-medium border shrink-0 transition-colors ${
        scopeFilter === 'sleeping'
          ? 'bg-accent-soft border-accent text-accent font-semibold'
          : 'bg-chrome-surface border-chrome text-chrome-secondary hover:text-chrome'
      }`}
    >
      <Moon className="w-3 h-3 text-[var(--aether-warning-fg)]" />
      <span>{t('switcher.sleepingOnly')}</span>
    </button>
  </div>
);
