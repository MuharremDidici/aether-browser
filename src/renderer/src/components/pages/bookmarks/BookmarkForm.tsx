import React from 'react';
import { FolderPlus } from 'lucide-react';

export interface BookmarkFormProps {
  compact: boolean;
  isEditing: boolean;
  formTitle: string;
  formUrl: string;
  formFolder: string;
  folders: string[];
  titleError: string;
  urlError: string;
  onTitleChange: (val: string) => void;
  onUrlChange: (val: string) => void;
  onFolderChange: (val: string) => void;
  onSubmit: (e: React.FormEvent) => void;
  onCancel: () => void;
  t: (key: string) => string;
}

export const BookmarkForm: React.FC<BookmarkFormProps> = ({
  compact,
  isEditing,
  formTitle,
  formUrl,
  formFolder,
  folders,
  titleError,
  urlError,
  onTitleChange,
  onUrlChange,
  onFolderChange,
  onSubmit,
  onCancel,
  t,
}) => (
  <form
    noValidate
    onSubmit={onSubmit}
    className="p-4 rounded-r-2xl bg-[var(--aether-tonal-surface-low)] space-y-3 shrink-0"
  >
    <div className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
      {isEditing ? t('bookmarks.edit') : t('bookmarks.new')}
    </div>
    <div className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-3'}`}>
      <input
        required
        aria-label={t('bookmarks.titlePlaceholder')}
        value={formTitle}
        onChange={(e) => onTitleChange(e.target.value)}
        placeholder={t('bookmarks.titlePlaceholder')}
        className="aether-input text-[12px]"
      />
      <input
        required
        aria-label={t('common.urlLabel')}
        value={formUrl}
        onChange={(e) => onUrlChange(e.target.value)}
        placeholder="https://example.com"
        className="aether-input text-[12px]"
      />
      <input
        aria-label={t('bookmarks.folderPlaceholder')}
        value={formFolder}
        onChange={(e) => onFolderChange(e.target.value)}
        list="aether-bookmark-folders"
        placeholder={t('bookmarks.folderPlaceholder')}
        className="aether-input text-[12px]"
      />
      <datalist id="aether-bookmark-folders">
        {folders.map((f) => (
          <option key={f} value={f} />
        ))}
      </datalist>
    </div>
    {(titleError || urlError) && (
      <p className="text-[11px] text-[var(--aether-danger-fg)]">{titleError || urlError}</p>
    )}
    <div className="flex justify-end gap-2">
      <button
        type="button"
        onClick={onCancel}
        className="aether-btn-secondary px-3 py-1.5 rounded-r-lg text-[12px]"
      >
        {t('common.cancel')}
      </button>
      <button
        type="submit"
        className="aether-btn-primary px-3.5 py-1.5 rounded-r-lg text-[12px]"
      >
        {t('common.save')}
      </button>
    </div>
  </form>
);

export const NewFolderForm: React.FC<{
  newFolderName: string;
  folderError: string;
  onChangeName: (val: string) => void;
  onSubmit: (e: React.FormEvent) => void;
  onCancel: () => void;
  t: (key: string) => string;
}> = ({ newFolderName, folderError, onChangeName, onSubmit, onCancel, t }) => (
  <form
    noValidate
    onSubmit={onSubmit}
    className="flex flex-wrap items-center gap-2 p-3 rounded-r-xl bg-[var(--aether-tonal-surface-low)] shrink-0"
  >
    <FolderPlus className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />
    <input
      autoFocus
      required
      value={newFolderName}
      aria-label={t('bookmarks.folderNamePlaceholder')}
      onChange={(e) => onChangeName(e.target.value)}
      placeholder={t('bookmarks.folderNamePlaceholder')}
      className="aether-input flex-1 min-w-0 text-[12px]"
    />
    <button
      type="submit"
      className="aether-btn-primary px-3.5 py-1.5 rounded-r-lg text-[12px] shrink-0"
    >
      {t('common.add')}
    </button>
    <button
      type="button"
      onClick={onCancel}
      className="aether-btn-secondary px-3 py-1.5 rounded-r-lg text-[12px] shrink-0"
    >
      {t('common.cancel')}
    </button>
    {folderError && (
      <p className="w-full text-[11px] text-[var(--aether-danger-fg)]">{folderError}</p>
    )}
  </form>
);
