import React from 'react';
import { Bookmark as BookmarkIcon, Copy, Edit2, ExternalLink, GripVertical, Trash2 } from 'lucide-react';
import type { Bookmark } from '@shared/types';
import { isSafeChromeImageSrc } from '../../../utils/format';
import { Checkbox } from '../../Checkbox';

interface BookmarkRowProps {
  bm: Bookmark;
  compact: boolean;
  canDragReorder: boolean;
  isChecked: boolean;
  isDragged: boolean;
  isDragOver: boolean;
  faviconFailed: boolean;
  confirmDelete: boolean;
  folderDisplay: string;
  onDragStart: (id: string) => void;
  onDragOver: (id: string, e: React.DragEvent) => void;
  onDragLeave: (id: string) => void;
  onDrop: (id: string, e: React.DragEvent) => void;
  onDragEnd: () => void;
  onToggleSelect: (id: string) => void;
  onOpen: (url: string, background: boolean) => void;
  onFaviconError: (id: string) => void;
  onCopyUrl: (url: string) => void;
  onEdit: (bm: Bookmark) => void;
  onRequestDelete: (id: string) => void;
  onConfirmDelete: (id: string) => void;
  onCancelDelete: () => void;
  t: (key: string) => string;
}

export const BookmarkRow: React.FC<BookmarkRowProps> = React.memo(
  ({
    bm,
    compact,
    canDragReorder,
    isChecked,
    isDragged,
    isDragOver,
    faviconFailed,
    confirmDelete,
    folderDisplay,
    onDragStart,
    onDragOver,
    onDragLeave,
    onDrop,
    onDragEnd,
    onToggleSelect,
    onOpen,
    onFaviconError,
    onCopyUrl,
    onEdit,
    onRequestDelete,
    onConfirmDelete,
    onCancelDelete,
    t,
  }) => {
    const showIcon = isSafeChromeImageSrc(bm.favicon) && !faviconFailed;
    return (
      <div
        draggable={canDragReorder}
        onDragStart={() => onDragStart(bm.id)}
        onDragOver={(e) => onDragOver(bm.id, e)}
        onDragLeave={() => onDragLeave(bm.id)}
        onDrop={(e) => onDrop(bm.id, e)}
        onDragEnd={onDragEnd}
        className={`group flex items-center gap-2.5 px-3.5 py-2.5 rounded-ae-lg transition-colors ${
          isDragOver && !isDragged
            ? 'bg-[var(--aether-tonal-surface)] ring-2 ring-[var(--aether-tonal-indigo)]'
            : isChecked
              ? 'bg-[var(--aether-tonal-surface)] ring-2 ring-[var(--aether-tonal-indigo)]'
              : 'bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)]'
        } ${isDragged ? 'opacity-50' : ''}`}
      >
        {canDragReorder && !compact && (
          <GripVertical className="w-3.5 h-3.5 text-chrome-muted opacity-40 group-hover:opacity-100 cursor-grab shrink-0" />
        )}
        <Checkbox checked={isChecked} onChange={() => onToggleSelect(bm.id)} ariaLabel={bm.title} />
        <button
          type="button"
          onClick={(e) => onOpen(bm.url, e.ctrlKey || e.metaKey)}
          onAuxClick={(e) => {
            if (e.button === 1) {
              e.preventDefault();
              onOpen(bm.url, true);
            }
          }}
          className="flex-1 min-w-0 flex items-center gap-2.5 text-start cursor-pointer"
        >
          {showIcon && bm.favicon ? (
            <img
              src={bm.favicon}
              alt=""
              className="w-4 h-4 rounded-ae-xs shrink-0 object-contain"
              onError={() => onFaviconError(bm.id)}
            />
          ) : (
            <BookmarkIcon className="w-4 h-4 text-status-warning-fg shrink-0" />
          )}
          <div className="flex-1 min-w-0">
            <div className="text-body font-medium truncate">{bm.title}</div>
            <div className="text-micro text-chrome-muted truncate">{bm.url}</div>
          </div>
        </button>
        {!compact && (
          <span className="font-mono text-micro px-2 py-0.5 rounded-ae-md bg-tonal-tile text-chrome-muted shadow-ae-rest shrink-0">
            {folderDisplay}
          </span>
        )}
        <div
          className={`flex items-center gap-0.5 shrink-0 ${
            confirmDelete
              ? 'opacity-100'
              : 'opacity-70 sm:opacity-0 sm:group-hover:opacity-100 group-focus-within:opacity-100 focus-within:opacity-100'
          }`}
        >
          <button
            type="button"
            aria-label={t('bookmarks.openNewTab')}
            title={t('bookmarks.openNewTab')}
            onClick={(e) => {
              e.stopPropagation();
              onOpen(bm.url, true);
            }}
            className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
          >
            <ExternalLink className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            aria-label={t('bookmarks.copyUrl')}
            title={t('bookmarks.copyUrl')}
            onClick={(e) => {
              e.stopPropagation();
              onCopyUrl(bm.url);
            }}
            className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
          >
            <Copy className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            aria-label={t('common.edit')}
            title={t('common.edit')}
            onClick={(e) => {
              e.stopPropagation();
              onEdit(bm);
            }}
            className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
          >
            <Edit2 className="w-3.5 h-3.5" />
          </button>
          {confirmDelete ? (
            <div className="inline-flex items-center gap-1" onClick={(e) => e.stopPropagation()}>
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  onConfirmDelete(bm.id);
                }}
                className="aether-btn-danger px-2 py-0.5 rounded-ae-sm text-micro"
              >
                {t('common.confirm')}
              </button>
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  onCancelDelete();
                }}
                className="aether-btn-secondary px-2 py-0.5 rounded-ae-sm text-micro"
              >
                {t('common.cancel')}
              </button>
            </div>
          ) : (
            <button
              type="button"
              aria-label={t('bookmarks.deleteBookmark')}
              title={t('bookmarks.deleteBookmark')}
              onClick={(e) => {
                e.stopPropagation();
                onRequestDelete(bm.id);
              }}
              className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-status-danger-bg text-chrome-muted hover:text-status-danger-fg"
            >
              <Trash2 className="w-3.5 h-3.5" />
            </button>
          )}
        </div>
      </div>
    );
  }
);
BookmarkRow.displayName = 'BookmarkRow';
