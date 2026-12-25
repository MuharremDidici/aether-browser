import React from 'react';
import { Copy, ExternalLink, Pencil, Trash2 } from 'lucide-react';
import type { Bookmark } from '@shared/types';
import { FloatingLayerPortal } from './FloatingLayerPortal';
import { ModalShell } from './ModalShell';

export const BookmarksBarContextMenu: React.FC<{
  ctxMenu: { bm: Bookmark; x: number; y: number } | null;
  clampedCtxPos: { left: number; top: number } | null;
  ctxMenuRef: React.RefObject<HTMLDivElement | null>;
  onClose: () => void;
  onKeyDown: (e: React.KeyboardEvent<HTMLDivElement>) => void;
  onOpenNewTab: (url: string) => void;
  onEdit: (bm: Bookmark) => void;
  onCopyUrl: (url: string) => void;
  onDelete: (id: string) => void;
  t: (key: string) => string;
}> = ({
  ctxMenu,
  clampedCtxPos,
  ctxMenuRef,
  onClose,
  onKeyDown,
  onOpenNewTab,
  onEdit,
  onCopyUrl,
  onDelete,
  t,
}) => {
  if (!ctxMenu) return null;
  const menuLeft =
    clampedCtxPos?.left ?? Math.max(8, Math.min(ctxMenu.x, window.innerWidth - 200));
  const menuTop =
    clampedCtxPos?.top ?? Math.max(8, Math.min(ctxMenu.y, window.innerHeight - 170));

  return (
    <FloatingLayerPortal>
      <div
        className="fixed inset-0 z-popover"
        onMouseDown={(e) => {
          if (e.target === e.currentTarget) onClose();
        }}
        onContextMenu={(e) => {
          e.preventDefault();
          onClose();
        }}
      >
        <div
          ref={ctxMenuRef}
          tabIndex={-1}
          role="menu"
          aria-label={ctxMenu.bm.title || t('bookmarks.title')}
          data-aether-cutout="true"
          data-cutout-interactive="true"
          className="surface-popover fixed w-48 max-w-[calc(100vw-16px)] rounded-ae-2xl bg-[var(--aether-tonal-surface-low)] p-1.5 space-y-0.5 text-caption text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
          style={{ left: menuLeft, top: menuTop }}
          onClick={(e) => e.stopPropagation()}
          onKeyDown={onKeyDown}
        >
          <button
            type="button"
            role="menuitem"
            tabIndex={-1}
            onClick={() => onOpenNewTab(ctxMenu.bm.url)}
            className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] focus-visible:bg-[var(--aether-tonal-surface-high)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent text-start transition-colors"
          >
            <ExternalLink className="w-3.5 h-3.5 text-chrome-muted" />
            {t('bookmarks.openNewTab')}
          </button>
          <button
            type="button"
            role="menuitem"
            tabIndex={-1}
            onClick={() => onEdit(ctxMenu.bm)}
            className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] focus-visible:bg-[var(--aether-tonal-surface-high)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent text-start transition-colors"
          >
            <Pencil className="w-3.5 h-3.5 text-chrome-muted" />
            {t('common.edit')}
          </button>
          <button
            type="button"
            role="menuitem"
            tabIndex={-1}
            onClick={() => onCopyUrl(ctxMenu.bm.url)}
            className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] focus-visible:bg-[var(--aether-tonal-surface-high)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent text-start transition-colors"
          >
            <Copy className="w-3.5 h-3.5 text-chrome-muted" />
            {t('bookmarks.copyUrl')}
          </button>
          <div className="my-1 h-px mx-1.5 bg-[var(--aether-tonal-surface-high)]" />
          <button
            type="button"
            role="menuitem"
            tabIndex={-1}
            onClick={() => onDelete(ctxMenu.bm.id)}
            className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-ae-lg hover:bg-[var(--aether-danger-bg)] focus-visible:bg-[var(--aether-danger-bg)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent text-[var(--aether-danger-fg)] text-start transition-colors"
          >
            <Trash2 className="w-3.5 h-3.5" />
            {t('bookmarks.deleteBookmark')}
          </button>
        </div>
      </div>
    </FloatingLayerPortal>
  );
};

export const BookmarksBarEditModal: React.FC<{
  editingBm: Bookmark | null;
  editTitle: string;
  editUrl: string;
  editFolder: string;
  editUrlError: string;
  onChangeTitle: (value: string) => void;
  onChangeUrl: (value: string) => void;
  onChangeFolder: (value: string) => void;
  onSubmit: (e: React.FormEvent) => void;
  onClose: () => void;
  t: (key: string) => string;
}> = ({
  editingBm,
  editTitle,
  editUrl,
  editFolder,
  editUrlError,
  onChangeTitle,
  onChangeUrl,
  onChangeFolder,
  onSubmit,
  onClose,
  t,
}) => (
  <ModalShell
    isOpen={editingBm !== null}
    onClose={onClose}
    ariaLabel={t('bookmarks.editBookmark')}
    title={t('bookmarks.editBookmark')}
    icon={<Pencil className="w-4 h-4 text-accent" />}
    closeLabel={t('common.close')}
    scrim
  >
    <form onSubmit={onSubmit} className="p-4 space-y-3 text-caption">
      <label className="block space-y-1">
        <span className="text-micro text-chrome-muted">{t('bookmarks.titlePlaceholder')}</span>
        <input
          autoFocus
          value={editTitle}
          onChange={(e) => onChangeTitle(e.target.value)}
          className="aether-input w-full px-3 py-1.5 text-caption"
        />
      </label>
      <label className="block space-y-1">
        <span className="text-micro text-chrome-muted">URL</span>
        <input
          value={editUrl}
          onChange={(e) => onChangeUrl(e.target.value)}
          className={`aether-input w-full px-3 py-1.5 font-mono text-caption ${
            editUrlError
              ? 'ring-1 ring-[var(--aether-danger-border)] focus-visible:ring-[var(--aether-danger-fg)]'
              : ''
          }`}
        />
        {editUrlError && (
          <span className="block text-micro text-[var(--aether-danger-fg)]">{editUrlError}</span>
        )}
      </label>
      <label className="block space-y-1">
        <span className="text-micro text-chrome-muted">{t('bookmarks.folderPlaceholder')}</span>
        <input
          value={editFolder}
          onChange={(e) => onChangeFolder(e.target.value)}
          className="aether-input w-full px-3 py-1.5 text-caption"
        />
      </label>
      <div className="flex items-center justify-end gap-2 pt-1">
        <button type="button" onClick={onClose} className="aether-btn-secondary px-3 py-1.5 text-caption">
          {t('common.cancel')}
        </button>
        <button type="submit" className="aether-btn-primary px-3.5 py-1.5 text-caption">
          {t('common.save')}
        </button>
      </div>
    </form>
  </ModalShell>
);
