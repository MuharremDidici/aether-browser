import React from 'react';
import { RotateCcw, Search, Trash2, X } from 'lucide-react';
import type { Bookmark } from '@shared/types';

interface BookmarksSearchBarProps {
  search: string;
  visibleCount: number;
  selectedCount: number;
  confirmBulkDelete: boolean;
  deletedBulkUndo: Bookmark[] | null;
  onSearchChange: (val: string) => void;
  onToggleSelectAll: () => void;
  onRequestBulkDelete: () => void;
  onConfirmBulkDelete: () => void;
  onCancelBulkDelete: () => void;
  onUndoBulkDelete: () => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const BookmarksSearchBar: React.FC<BookmarksSearchBarProps> = ({
  search,
  visibleCount,
  selectedCount,
  confirmBulkDelete,
  deletedBulkUndo,
  onSearchChange,
  onToggleSelectAll,
  onRequestBulkDelete,
  onConfirmBulkDelete,
  onCancelBulkDelete,
  onUndoBulkDelete,
  t,
}) => (
  <>
    <div className="flex flex-wrap items-center gap-2 shrink-0">
      <div className="flex items-center gap-2 flex-1 min-w-[160px] h-10 px-3.5 rounded-ae-lg bg-tonal-surface-low border border-transparent focus-within:bg-tonal-tile focus-within:border-accent focus-within:shadow-ae-rest">
        <Search className="w-4 h-4 text-chrome-muted shrink-0" />
        <input
          value={search}
          aria-label={t('bookmarks.searchPlaceholder')}
          onChange={(e) => onSearchChange(e.target.value)}
          placeholder={t('bookmarks.searchPlaceholder')}
          className="flex-1 min-w-0 bg-transparent text-body focus-visible:outline-none placeholder:text-chrome-muted"
        />
        {search && (
          <button
            type="button"
            aria-label={t('common.clear')}
            onClick={() => onSearchChange('')}
            className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-full hover:bg-tonal-surface text-chrome-muted hover:text-chrome"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        )}
      </div>
      {visibleCount > 0 && (
        <div className="flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            onClick={onToggleSelectAll}
            className="px-3 py-2 rounded-ae-lg bg-tonal-surface-low hover:bg-tonal-surface text-micro font-medium tabular-nums"
          >
            {selectedCount > 0
              ? `${t('bookmarks.clearSelection')} (${selectedCount})`
              : t('bookmarks.selectAll')}
          </button>
          {selectedCount > 0 &&
            (confirmBulkDelete ? (
              <div className="inline-flex items-center gap-1">
                <button
                  type="button"
                  onClick={onConfirmBulkDelete}
                  className="aether-btn-danger px-2.5 py-2 text-caption"
                >
                  {t('common.confirm')} ({selectedCount})
                </button>
                <button
                  type="button"
                  onClick={onCancelBulkDelete}
                  className="aether-btn-secondary px-2.5 py-2 text-caption"
                >
                  {t('common.cancel')}
                </button>
              </div>
            ) : (
              <button
                type="button"
                onClick={onRequestBulkDelete}
                className="aether-btn-danger px-3 py-2 text-caption"
              >
                <Trash2 className="w-3 h-3" />
                {t('bookmarks.deleteSelected')} ({selectedCount})
              </button>
            ))}
        </div>
      )}
    </div>

    {deletedBulkUndo && deletedBulkUndo.length > 0 && (
      <div className="flex items-center justify-between gap-2 px-3.5 py-2.5 rounded-ae-lg bg-tonal-surface-low text-caption shrink-0">
        <span className="truncate text-chrome-secondary">
          {t('bookmarks.deleteSelected')} ({deletedBulkUndo.length})
        </span>
        <button
          type="button"
          onClick={onUndoBulkDelete}
          className="inline-flex items-center gap-1 text-tonal-teal font-semibold hover:underline shrink-0"
        >
          <RotateCcw className="w-3.5 h-3.5" />
          {t('common.undo')}
        </button>
      </div>
    )}
  </>
);
