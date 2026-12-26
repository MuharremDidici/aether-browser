import React from 'react';
import { Edit2, Folder, Trash2 } from 'lucide-react';

interface BookmarksFolderSidebarProps {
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
          className="flex-1 min-w-0 px-3 py-2 rounded-ae-lg bg-tonal-surface-low text-caption text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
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
    <aside className="w-full md:w-56 md:self-start max-h-48 md:max-h-full shrink-0 rounded-ae-2xl bg-tonal-surface-low p-3 space-y-1 overflow-y-auto">
      <button
        type="button"
        onClick={() => onSelectFolder(null)}
        className={`w-full flex items-center justify-between gap-2 px-3 py-2 rounded-ae-lg text-caption font-medium transition-colors ${
          selectedFolder === null
            ? 'bg-tonal-tile text-chrome font-semibold shadow-ae-rest'
            : 'text-chrome-secondary hover:text-chrome hover:bg-tonal-surface'
        }`}
      >
        <span className="truncate">{t('bookmarks.allBookmarks')}</span>
        <span className="font-mono text-micro tabular-nums opacity-75">{totalCount}</span>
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
                className="flex-1 min-w-0 px-2 py-1 rounded-ae-md bg-chrome-bg border border-accent text-micro focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
              />
              <button
                type="submit"
                className="aether-btn-primary px-2 py-1 rounded-ae-md text-caption shrink-0"
              >
                {t('common.save')}
              </button>
              <button
                type="button"
                onClick={onCancelRename}
                className="aether-btn-secondary px-1.5 py-1 rounded-ae-md text-caption shrink-0"
              >
                {t('common.cancel')}
              </button>
            </form>
          );
        }

        return (
          <div
            key={f}
            className={`group flex items-center justify-between gap-1 px-2.5 py-2 rounded-ae-lg text-caption transition-colors ${
              selectedFolder === f
                ? 'bg-tonal-tile text-chrome font-semibold shadow-ae-rest'
                : 'text-chrome-muted hover:text-chrome hover:bg-tonal-surface'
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
                  className="aether-btn-danger px-1.5 py-0.5 rounded-ae-xs text-caption"
                >
                  {t('common.confirm')}
                </button>
                <button
                  type="button"
                  onClick={onCancelDelete}
                  className="aether-btn-secondary px-1 py-0.5 rounded-ae-xs text-caption"
                >
                  {t('common.cancel')}
                </button>
              </div>
            ) : (
              <div className="flex items-center gap-0.5 shrink-0">
                <span
                  className={`text-micro tabular-nums opacity-75 ${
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
                      className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-chrome-elevated text-chrome-muted hover:text-chrome"
                    >
                      <Edit2 className="w-3 h-3" />
                    </button>
                    <button
                      type="button"
                      aria-label={`${t('bookmarks.folderDelete')}: ${f}`}
                      title={t('bookmarks.folderDelete')}
                      onClick={() => onRequestDelete(f)}
                      className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-status-danger-bg text-chrome-muted hover:text-status-danger-fg"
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
