import React from 'react';
import { Edit2, Folder, Trash2 } from 'lucide-react';

export interface BookmarksFolderSidebarProps {
  compact: boolean;
  defaultFolderId: string;
  totalCount: number;
  folders: string[];
  folderCounts: Map<string, number>;
  selectedFolder: string | null;
  renamingFolder: string | null;
  renameFolderInput: string;
  confirmDeleteFolder: string | null;
  getFolderDisplay: (folderName: string) => string;
  onSelectFolder: (folder: string | null) => void;
  onStartRename: (folder: string) => void;
  onRenameInputChange: (val: string) => void;
  onRenameSubmit: (folder: string) => void;
  onCancelRename: () => void;
  onRequestDelete: (folder: string) => void;
  onConfirmDelete: (folder: string) => void;
  onCancelDelete: () => void;
  t: (key: string) => string;
}

export const BookmarksFolderSidebar: React.FC<BookmarksFolderSidebarProps> = ({
  compact,
  defaultFolderId,
  totalCount,
  folders,
  folderCounts,
  selectedFolder,
  renamingFolder,
  renameFolderInput,
  confirmDeleteFolder,
  getFolderDisplay,
  onSelectFolder,
  onStartRename,
  onRenameInputChange,
  onRenameSubmit,
  onCancelRename,
  onRequestDelete,
  onConfirmDelete,
  onCancelDelete,
  t,
}) => {
  if (compact) {
    return (
      <div className="flex items-center gap-2 shrink-0">
        <select
          aria-label={t('bookmarks.folder')}
          value={selectedFolder ?? ''}
          onChange={(e) => onSelectFolder(e.target.value || null)}
          className="flex-1 min-w-0 px-3 py-2 rounded-r-lg bg-[var(--aether-tonal-surface-low)] text-[12px] text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
        >
          <option value="">
            {t('bookmarks.allBookmarks')} ({totalCount})
          </option>
          {folders.map((f) => (
            <option key={f} value={f}>
              {getFolderDisplay(f)} ({folderCounts.get(f) ?? 0})
            </option>
          ))}
        </select>
      </div>
    );
  }

  return (
    <aside className="w-full md:w-56 md:self-start max-h-48 md:max-h-full shrink-0 rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-3 space-y-1 overflow-y-auto">
      <button
        type="button"
        onClick={() => onSelectFolder(null)}
        className={`w-full flex items-center justify-between gap-2 px-3 py-2 rounded-r-lg text-[12px] font-medium transition-colors ${
          selectedFolder === null
            ? 'bg-tonal-tile text-chrome font-semibold shadow-[var(--aether-shadow-rest)]'
            : 'text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
        }`}
      >
        <span className="truncate">{t('bookmarks.allBookmarks')}</span>
        <span className="font-mono text-[11px] tabular-nums opacity-75">{totalCount}</span>
      </button>

      {folders.map((f) => {
        const isDefault = f === defaultFolderId;
        const isRenaming = renamingFolder === f;
        const isDeleting = confirmDeleteFolder === f;
        const count = folderCounts.get(f) ?? 0;

        if (isRenaming) {
          return (
            <form
              key={f}
              noValidate
              onSubmit={(e) => {
                e.preventDefault();
                onRenameSubmit(f);
              }}
              className="flex items-center gap-1 p-1"
            >
              <input
                autoFocus
                aria-label={t('bookmarks.folderRename')}
                value={renameFolderInput}
                onChange={(e) => onRenameInputChange(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Escape') onCancelRename();
                }}
                className="flex-1 min-w-0 px-2 py-1 rounded-r-md bg-chrome-bg border border-accent text-[11px] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
              />
              <button
                type="submit"
                className="px-2 py-1 rounded-r-md bg-accent text-[var(--aether-accent-fg)] text-[11px] shrink-0"
              >
                {t('common.save')}
              </button>
              <button
                type="button"
                onClick={onCancelRename}
                className="px-1.5 py-1 rounded-r-md bg-chrome-elevated text-chrome-muted hover:text-chrome text-[11px] shrink-0"
              >
                {t('common.cancel')}
              </button>
            </form>
          );
        }

        return (
          <div
            key={f}
            className={`group flex items-center justify-between gap-1 px-2.5 py-2 rounded-r-lg text-[12px] transition-colors ${
              selectedFolder === f
                ? 'bg-tonal-tile text-chrome font-semibold shadow-[var(--aether-shadow-rest)]'
                : 'text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
            }`}
          >
            <button
              type="button"
              onClick={() => onSelectFolder(f)}
              className="flex-1 min-w-0 flex items-center gap-2 text-start"
            >
              <Folder className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{getFolderDisplay(f)}</span>
            </button>
            {isDeleting ? (
              <div className="flex items-center gap-1 shrink-0">
                <button
                  type="button"
                  onClick={() => onConfirmDelete(f)}
                  className="px-1.5 py-0.5 rounded bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[11px] font-semibold"
                >
                  {t('common.confirm')}
                </button>
                <button
                  type="button"
                  onClick={onCancelDelete}
                  className="px-1 py-0.5 rounded bg-chrome-elevated text-[11px]"
                >
                  {t('common.cancel')}
                </button>
              </div>
            ) : (
              <div className="flex items-center gap-0.5 shrink-0">
                <span
                  className={`text-[11px] tabular-nums opacity-75 ${
                    !isDefault ? 'sm:group-hover:hidden group-focus-within:hidden' : ''
                  }`}
                >
                  {count}
                </span>
                {!isDefault && (
                  <div className="flex opacity-75 sm:opacity-0 sm:group-hover:opacity-100 group-focus-within:opacity-100 focus-within:opacity-100 items-center gap-0.5">
                    <button
                      type="button"
                      aria-label={`${t('bookmarks.folderRename')}: ${f}`}
                      title={t('bookmarks.folderRename')}
                      onClick={() => onStartRename(f)}
                      className="p-0.5 rounded hover:bg-chrome-elevated text-chrome-muted hover:text-chrome"
                    >
                      <Edit2 className="w-3 h-3" />
                    </button>
                    <button
                      type="button"
                      aria-label={`${t('bookmarks.folderDelete')}: ${f}`}
                      title={t('bookmarks.folderDelete')}
                      onClick={() => onRequestDelete(f)}
                      className="p-0.5 rounded hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                    >
                      <Trash2 className="w-3 h-3" />
                    </button>
                  </div>
                )}
              </div>
            )}
          </div>
        );
      })}
    </aside>
  );
};
