import React from 'react';
import { Globe, Lock, Search, Trash2, X } from 'lucide-react';
import type { Workspace } from '@shared/types';
import { getGroupColorVar } from '../../../utils/theme';
import { getLocalizedWorkspaceName } from '../../TabItem';

interface HistoryFiltersBarProps {
  isLockedToActive: boolean;
  activeWorkspace: Workspace | null;
  visibleFilterWorkspaces: Workspace[];
  effectiveScope: string;
  search: string;
  entriesCount: number;
  selectedCount: number;
  confirmDeleteSelected: boolean;
  onSelectScope: (scope: string) => void;
  onSearchChange: (val: string) => void;
  onToggleSelectAll: () => void;
  onRequestDeleteSelected: () => void;
  onConfirmDeleteSelected: () => void;
  onCancelDeleteSelected: () => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const HistoryFiltersBar: React.FC<HistoryFiltersBarProps> = ({
  isLockedToActive,
  activeWorkspace,
  visibleFilterWorkspaces,
  effectiveScope,
  search,
  entriesCount,
  selectedCount,
  confirmDeleteSelected,
  onSelectScope,
  onSearchChange,
  onToggleSelectAll,
  onRequestDeleteSelected,
  onConfirmDeleteSelected,
  onCancelDeleteSelected,
  t,
}) => (
  <>
    {isLockedToActive ? (
      <div className="flex items-center gap-2 px-3.5 py-2.5 rounded-ae-lg bg-status-warning-bg border border-status-warning-border text-caption text-status-warning-fg shrink-0">
        <Lock className="w-3.5 h-3.5 shrink-0" />
        <span className="truncate">{t('history.strictIsolationNotice')}</span>
        {activeWorkspace && (
          <span className="ms-auto flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-tonal-tile shadow-ae-rest text-micro text-chrome shrink-0">
            <span
              className="w-2 h-2 rounded-full"
              style={{ backgroundColor: getGroupColorVar(activeWorkspace.color) }}
            />
            {getLocalizedWorkspaceName(activeWorkspace, t)}
          </span>
        )}
      </div>
    ) : (
      <div className="flex items-center gap-1.5 flex-wrap shrink-0">
        {visibleFilterWorkspaces.map((ws) => {
          const active = effectiveScope === ws.id;
          return (
            <button
              key={ws.id}
              type="button"
              aria-pressed={active}
              onClick={() => onSelectScope(ws.id)}
              className={`flex items-center gap-1.5 h-7 px-3 rounded-full text-micro font-medium transition-colors ${
                active
                  ? 'bg-tonal-indigo text-tonal-on-indigo font-semibold'
                  : 'bg-tonal-surface-low hover:bg-tonal-surface text-chrome-muted hover:text-chrome'
              }`}
            >
              <span
                className="w-2 h-2 rounded-full shrink-0"
                style={{ backgroundColor: getGroupColorVar(ws.color) }}
              />
              <span>{getLocalizedWorkspaceName(ws, t)}</span>
            </button>
          );
        })}
        <button
          type="button"
          aria-pressed={effectiveScope === 'all'}
          onClick={() => onSelectScope('all')}
          className={`flex items-center gap-1.5 h-7 px-3 rounded-full text-micro font-medium transition-colors ${
            effectiveScope === 'all'
              ? 'bg-tonal-indigo text-tonal-on-indigo font-semibold'
              : 'bg-tonal-surface-low hover:bg-tonal-surface text-chrome-muted hover:text-chrome'
          }`}
        >
          <Globe className="w-3 h-3" />
          <span>{t('history.allWorkspaces')}</span>
        </button>
      </div>
    )}

    <div className="flex items-center gap-2 h-10 px-3.5 rounded-ae-lg bg-tonal-surface-low border border-transparent focus-within:bg-tonal-tile focus-within:border-accent focus-within:shadow-ae-rest shrink-0">
      <Search className="w-4 h-4 text-chrome-muted shrink-0" />
      <input
        value={search}
        onChange={(e) => onSearchChange(e.target.value)}
        placeholder={t('history.searchPlaceholder')}
        aria-label={t('history.searchPlaceholder')}
        className="flex-1 min-w-0 bg-transparent text-body focus-visible:outline-none placeholder:text-chrome-muted"
      />
      {search && (
        <button
          type="button"
          aria-label={t('common.clear')}
          title={t('common.clear')}
          onClick={() => onSearchChange('')}
          className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-full hover:bg-tonal-surface text-chrome-muted hover:text-chrome"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      )}
    </div>

    {entriesCount > 0 && (
      <div className="flex items-center justify-between gap-2 flex-wrap px-1 shrink-0">
        <div className="flex items-center gap-2 flex-wrap">
          <button
            type="button"
            onClick={onToggleSelectAll}
            className="px-3 py-1 rounded-ae-md bg-tonal-surface-low hover:bg-tonal-surface text-caption font-medium text-chrome"
          >
            {selectedCount > 0 ? t('history.clearSelection') : t('history.selectAll')}
          </button>
          {selectedCount > 0 &&
            (confirmDeleteSelected ? (
              <div className="inline-flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={onConfirmDeleteSelected}
                  className="aether-btn-danger px-2.5 py-1 rounded-ae-md text-caption"
                >
                  {t('common.confirm')} ({selectedCount})
                </button>
                <button
                  type="button"
                  onClick={onCancelDeleteSelected}
                  className="aether-btn-secondary px-2.5 py-1 rounded-ae-md text-caption"
                >
                  {t('common.cancel')}
                </button>
              </div>
            ) : (
              <button
                type="button"
                onClick={onRequestDeleteSelected}
                className="aether-btn-danger px-2.5 py-1 rounded-ae-md text-caption"
              >
                <Trash2 className="w-3 h-3" />
                {t('history.deleteSelected', { count: selectedCount })}
              </button>
            ))}
        </div>
      </div>
    )}
  </>
);
