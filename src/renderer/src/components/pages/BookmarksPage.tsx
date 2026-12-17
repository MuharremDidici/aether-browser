import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Bookmark as BookmarkIcon,
  Copy,
  Download,
  Edit2,
  ExternalLink,
  Folder,
  FolderPlus,
  GripVertical,
  Plus,
  RotateCcw,
  Search,
  Trash2,
  Upload,
  X,
} from 'lucide-react';
import type { Bookmark } from '@shared/types';
import * as sharedConstants from '@shared/constants';
import { useApi, useBookmarks, useTabsCore, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { isSafeChromeImageSrc } from '../../utils/format';
import { openUrlInBrowser } from '../../utils/navigation';
import { useVirtualList } from '../../hooks/useVirtualList';
import { Checkbox } from '../Checkbox';
import { normalizeQuickDialUrl as validateBookmarkUrl } from './newtab/ntpTypes';

const BOOKMARKS_BAR_FOLDER_ID =
  (sharedConstants as { BOOKMARKS_BAR_FOLDER_ID?: string }).BOOKMARKS_BAR_FOLDER_ID ??
  'Bookmarks Bar';
const CUSTOM_FOLDERS_STORAGE_KEY = 'aether.bookmarks.customFolders';
const MAX_IMPORT_HTML_BYTES = 20 * 1024 * 1024;

function loadCustomFolders(): string[] {
  try {
    const raw = localStorage.getItem(CUSTOM_FOLDERS_STORAGE_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return Array.from(
      new Set(
        parsed
          .filter((f): f is string => typeof f === 'string')
          .map((f) => f.trim())
          .filter((f) => Boolean(f) && f !== BOOKMARKS_BAR_FOLDER_ID)
      )
    );
  } catch {
    return [];
  }
}

function saveCustomFolders(list: string[]): void {
  try {
    localStorage.setItem(CUSTOM_FOLDERS_STORAGE_KEY, JSON.stringify(list));
  } catch {
    // ignore storage errors
  }
}

export const BookmarksPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const api = useApi();
  const { activeTabId } = useTabsCore();
  const { bookmarks, refreshBookmarks } = useBookmarks();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [search, setSearch] = useState('');
  const [selectedFolder, setSelectedFolder] = useState<string | null>(null);
  const [editing, setEditing] = useState<Bookmark | null>(null);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [formTitle, setFormTitle] = useState('');
  const [formUrl, setFormUrl] = useState('');
  const [formFolder, setFormFolder] = useState(BOOKMARKS_BAR_FOLDER_ID);
  const [urlError, setUrlError] = useState('');
  const [titleError, setTitleError] = useState('');

  const [customFolders, setCustomFolders] = useState<string[]>(() => loadCustomFolders());
  const [creatingFolder, setCreatingFolder] = useState(false);
  const [newFolderName, setNewFolderName] = useState('');
  const [folderError, setFolderError] = useState('');
  const [renamingFolder, setRenamingFolder] = useState<string | null>(null);
  const [renameFolderInput, setRenameFolderInput] = useState('');
  const [confirmDeleteFolder, setConfirmDeleteFolder] = useState<string | null>(null);

  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [confirmBulkDelete, setConfirmBulkDelete] = useState(false);
  const [deletedBulkUndo, setDeletedBulkUndo] = useState<Bookmark[] | null>(null);
  const bulkUndoTimerRef = useRef<number | null>(null);
  const [failedFavicons, setFailedFavicons] = useState<Record<string, boolean>>({});
  const [draggedId, setDraggedId] = useState<string | null>(null);
  const [dragOverId, setDragOverId] = useState<string | null>(null);

  const fileInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    return () => {
      if (bulkUndoTimerRef.current !== null) {
        window.clearTimeout(bulkUndoTimerRef.current);
      }
    };
  }, []);

  const getFolderDisplay = (folderName: string) =>
    folderName === BOOKMARKS_BAR_FOLDER_ID ? t('bookmarks.barDefault') : folderName;

  const isProtectedBarFolderName = (name: string) => {
    const normalized = name.trim().toLowerCase();
    const localizedDefault = t('bookmarks.barDefault').trim().toLowerCase();
    return (
      normalized === BOOKMARKS_BAR_FOLDER_ID.toLowerCase() ||
      (localizedDefault.length > 0 && normalized === localizedDefault)
    );
  };

  const folders = useMemo(() => {
    const set = new Set<string>([BOOKMARKS_BAR_FOLDER_ID, ...customFolders]);
    bookmarks.forEach((b) => set.add(b.folder || BOOKMARKS_BAR_FOLDER_ID));
    return Array.from(set);
  }, [bookmarks, customFolders]);

  const folderCounts = useMemo(() => {
    const counts = new Map<string, number>();
    for (const bm of bookmarks) {
      const f = bm.folder || BOOKMARKS_BAR_FOLDER_ID;
      counts.set(f, (counts.get(f) ?? 0) + 1);
    }
    return counts;
  }, [bookmarks]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return bookmarks.filter((b) => {
      if (selectedFolder !== null && (b.folder || BOOKMARKS_BAR_FOLDER_ID) !== selectedFolder) {
        return false;
      }
      if (!q) return true;
      return b.title.toLowerCase().includes(q) || b.url.toLowerCase().includes(q);
    });
  }, [bookmarks, search, selectedFolder]);

  useEffect(() => {
    const visibleIds = new Set(filtered.map((b) => b.id));
    setSelectedIds((prev) => {
      if (prev.size === 0) return prev;
      const next = new Set<string>();
      for (const id of prev) {
        if (visibleIds.has(id)) next.add(id);
      }
      return next.size === prev.size ? prev : next;
    });
    setConfirmBulkDelete(false);
  }, [filtered]);

  const bookmarksVirtual = useVirtualList<Bookmark>({
    items: filtered,
    itemHeight: 62,
    overscan: 4,
  });

  const visibleBookmarks = useMemo(
    () => bookmarksVirtual.visibleItems.map((entry) => entry.item),
    [bookmarksVirtual.visibleItems]
  );
  const canDragReorder = !search.trim();

  const openBookmark = (url: string, background = false) => {
    void openUrlInBrowser(api, url, {
      activeTabId,
      background,
      onError: () => showToast(t('common.actionFailed'), 'error'),
    });
  };

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    const titleVal = formTitle.trim();
    const validUrl = validateBookmarkUrl(formUrl);
    if (!titleVal) {
      setTitleError(t('bookmarks.titlePlaceholder'));
      showToast(t('bookmarks.titlePlaceholder'), 'error');
      return;
    }
    setTitleError('');
    if (!validUrl) {
      setUrlError(t('bookmarks.invalidUrl'));
      showToast(t('bookmarks.invalidUrl'), 'error');
      return;
    }
    setUrlError('');
    const folderVal = formFolder.trim() || BOOKMARKS_BAR_FOLDER_ID;
    try {
      if (editing) {
        await api.bookmarks.update(editing.id, {
          title: titleVal,
          url: validUrl,
          folder: folderVal,
        });
        setFailedFavicons((prev) => {
          if (!prev[editing.id]) return prev;
          const next = { ...prev };
          delete next[editing.id];
          return next;
        });
        showToast(t('bookmarks.savedToast'), 'success');
      } else {
        await api.bookmarks.add({
          title: titleVal,
          url: validUrl,
          folder: folderVal,
        });
        showToast(t('bookmarks.new'), 'success');
      }
      setEditing(null);
      setAdding(false);
      setFormTitle('');
      setFormUrl('');
      await refreshBookmarks();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleCreateFolder = (e: React.FormEvent) => {
    e.preventDefault();
    const name = newFolderName.trim();
    if (!name) {
      setFolderError(t('bookmarks.folderNamePlaceholder'));
      return;
    }
    if (isProtectedBarFolderName(name)) {
      setFolderError(t('bookmarks.barProtected'));
      showToast(t('bookmarks.barProtected'), 'error');
      return;
    }
    setFolderError('');
    if (!folders.includes(name)) {
      setCustomFolders((prev) => {
        const next = prev.includes(name) ? prev : [...prev, name];
        saveCustomFolders(next);
        return next;
      });
    }
    setSelectedFolder(name);
    setFormFolder(name);
    setNewFolderName('');
    setCreatingFolder(false);
  };

  const handleRenameFolder = async (oldName: string) => {
    const nextName = renameFolderInput.trim();
    if (!nextName) {
      showToast(t('bookmarks.folderNamePlaceholder'), 'error');
      return;
    }
    if (oldName === BOOKMARKS_BAR_FOLDER_ID || isProtectedBarFolderName(nextName)) {
      showToast(t('bookmarks.barProtected'), 'error');
      setRenamingFolder(null);
      return;
    }
    if (nextName === oldName) {
      setRenamingFolder(null);
      return;
    }
    try {
      await api.bookmarks.renameFolder(oldName, nextName);
      setCustomFolders((prev) => {
        const mapped = prev.map((f) => (f === oldName ? nextName : f));
        const next = Array.from(new Set(mapped));
        saveCustomFolders(next);
        return next;
      });
      if (selectedFolder === oldName) setSelectedFolder(nextName);
      setRenamingFolder(null);
      await refreshBookmarks();
      showToast(t('bookmarks.savedToast'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleDeleteFolder = async (name: string) => {
    if (name === BOOKMARKS_BAR_FOLDER_ID) return;
    try {
      await api.bookmarks.deleteFolder(name);
      setCustomFolders((prev) => {
        const next = prev.filter((f) => f !== name);
        saveCustomFolders(next);
        return next;
      });
      if (selectedFolder === name) setSelectedFolder(null);
      setConfirmDeleteFolder(null);
      await refreshBookmarks();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleDropReorder = async (targetId: string) => {
    if (!draggedId || draggedId === targetId || !canDragReorder) {
      setDraggedId(null);
      setDragOverId(null);
      return;
    }
    const allIds = bookmarks.map((b) => b.id);
    const fromIdx = allIds.indexOf(draggedId);
    const toIdx = allIds.indexOf(targetId);
    setDraggedId(null);
    setDragOverId(null);
    if (fromIdx === -1 || toIdx === -1 || fromIdx === toIdx) return;
    const [moved] = allIds.splice(fromIdx, 1);
    if (!moved) return;
    allIds.splice(toIdx, 0, moved);
    try {
      await api.bookmarks.reorder(allIds);
      await refreshBookmarks();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleBulkDelete = async () => {
    const ids = Array.from(selectedIds);
    if (ids.length === 0) return;
    const idSet = new Set(ids);
    const snapshot = bookmarks.filter((b) => idSet.has(b.id));
    try {
      const failedIds = new Set<string>();
      const CHUNK_SIZE = 20;
      for (let i = 0; i < ids.length; i += CHUNK_SIZE) {
        const chunk = ids.slice(i, i + CHUNK_SIZE);
        const results = await Promise.allSettled(chunk.map((id) => api.bookmarks.remove(id)));
        results.forEach((res, idx) => {
          const failedId = chunk[idx];
          if (res.status === 'rejected' && failedId) {
            failedIds.add(failedId);
          }
        });
      }
      const deletedSnapshot = snapshot.filter((b) => !failedIds.has(b.id));
      if (deletedSnapshot.length > 0) {
        setDeletedBulkUndo(deletedSnapshot);
        if (bulkUndoTimerRef.current !== null) {
          window.clearTimeout(bulkUndoTimerRef.current);
        }
        bulkUndoTimerRef.current = window.setTimeout(() => {
          bulkUndoTimerRef.current = null;
          setDeletedBulkUndo(null);
        }, 6000);
      }
      setSelectedIds(failedIds);
      setConfirmBulkDelete(false);
      await refreshBookmarks();
      if (failedIds.size > 0) {
        showToast(t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleUndoBulkDelete = async () => {
    const toRestore = deletedBulkUndo;
    if (!toRestore || toRestore.length === 0) return;
    setDeletedBulkUndo(null);
    if (bulkUndoTimerRef.current !== null) {
      window.clearTimeout(bulkUndoTimerRef.current);
      bulkUndoTimerRef.current = null;
    }
    try {
      const CHUNK_SIZE = 20;
      for (let i = 0; i < toRestore.length; i += CHUNK_SIZE) {
        const chunk = toRestore.slice(i, i + CHUNK_SIZE);
        await Promise.allSettled(
          chunk.map((bm) =>
            api.bookmarks.add({
              title: bm.title,
              url: bm.url,
              folder: bm.folder || BOOKMARKS_BAR_FOLDER_ID,
            })
          )
        );
      }
      await refreshBookmarks();
      showToast(t('bookmarks.savedToast'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleExport = async () => {
    try {
      const html = await api.bookmarks.exportHtml();
      const blob = new Blob([html], { type: 'text/html' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = 'aether-bookmarks.html';
      a.click();
      window.setTimeout(() => URL.revokeObjectURL(url), 1000);
      showToast(t('bookmarks.exportHtml'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleImportFile = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    if (file.size > MAX_IMPORT_HTML_BYTES) {
      showToast(t('common.actionFailed'), 'error');
      e.target.value = '';
      return;
    }
    try {
      const text = await file.text();
      const count = await api.bookmarks.importHtml(text);
      await refreshBookmarks();
      showToast(`${t('bookmarks.importHtml')}: ${count}`, 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      e.target.value = '';
    }
  };

  const handleCopyUrl = async (url: string) => {
    try {
      await navigator.clipboard.writeText(url);
      showToast(t('bookmarks.copyUrl'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const toggleSelect = (id: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const allVisibleSelected =
    visibleBookmarks.length > 0 && visibleBookmarks.every((b) => selectedIds.has(b.id));

  const toggleSelectAll = () => {
    if (allVisibleSelected || selectedIds.size > 0) {
      setSelectedIds(new Set());
      setConfirmBulkDelete(false);
    } else {
      setSelectedIds(new Set(visibleBookmarks.map((b) => b.id)));
    }
  };

  return (
    <div className={`h-full flex flex-col bg-[var(--aether-tonal-surface-lowest)] text-chrome ${compact ? 'p-3' : 'p-6 sm:p-8'}`}>
      <div
        className={`${compact ? 'w-full' : 'max-w-5xl mx-auto w-full'} flex flex-col h-full gap-4 min-h-0`}
      >
        {/* Header */}
        <div className="flex flex-wrap items-center justify-between gap-2.5 shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="w-9 h-9 rounded-[12px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center shrink-0">
              <BookmarkIcon className="w-4 h-4" />
            </div>
            <h1 className="font-display text-[22px] font-bold tracking-[-0.025em] truncate">
              {t('bookmarks.title')}
            </h1>
            <span className="px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-surface-low)] text-[11px] font-mono text-[var(--aether-tonal-teal)] tabular-nums">
              {bookmarks.length}
            </span>
          </div>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={() => {
                setEditing(null);
                setFormTitle('');
                setFormUrl('https://');
                setFormFolder(
                  selectedFolder === null ? BOOKMARKS_BAR_FOLDER_ID : selectedFolder
                );
                setUrlError('');
                setTitleError('');
                setAdding(true);
              }}
              className="flex items-center gap-1.5 px-3.5 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95"
            >
              <Plus className="w-3.5 h-3.5" />
              {t('common.add')}
            </button>
            <button
              type="button"
              onClick={() => setCreatingFolder((v) => !v)}
              aria-label={t('bookmarks.folderNew')}
              title={t('bookmarks.folderNew')}
              className="p-2 rounded-[12px] bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome transition-colors"
            >
              <FolderPlus className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={() => void handleExport()}
              aria-label={t('bookmarks.exportHtml')}
              title={t('bookmarks.exportHtml')}
              className="p-2 rounded-[12px] bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome transition-colors"
            >
              <Download className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={() => fileInputRef.current?.click()}
              aria-label={t('bookmarks.importHtml')}
              title={t('bookmarks.importHtml')}
              className="p-2 rounded-[12px] bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome transition-colors"
            >
              <Upload className="w-3.5 h-3.5" />
            </button>
            <input
              ref={fileInputRef}
              type="file"
              accept=".html,.htm"
              aria-label={t('bookmarks.importHtml')}
              onChange={(e) => void handleImportFile(e)}
              className="hidden"
            />
          </div>
        </div>

        {/* New Folder Inline Form */}
        {creatingFolder && (
          <form
            noValidate
            onSubmit={handleCreateFolder}
            className="flex flex-wrap items-center gap-2 p-3 rounded-[16px] bg-[var(--aether-tonal-surface-low)] shrink-0"
          >
            <FolderPlus className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />
            <input
              autoFocus
              required
              value={newFolderName}
              aria-label={t('bookmarks.folderNamePlaceholder')}
              onChange={(e) => {
                setNewFolderName(e.target.value);
                if (folderError) setFolderError('');
              }}
              placeholder={t('bookmarks.folderNamePlaceholder')}
              className="flex-1 min-w-0 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] outline-none"
            />
            <button
              type="submit"
              className="px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold shrink-0"
            >
              {t('common.add')}
            </button>
            <button
              type="button"
              onClick={() => {
                setCreatingFolder(false);
                setFolderError('');
              }}
              className="px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] text-chrome-muted shrink-0"
            >
              {t('common.cancel')}
            </button>
            {folderError && (
              <p className="w-full text-[11px] text-[var(--aether-danger-fg)]">{folderError}</p>
            )}
          </form>
        )}

        {/* Main Two-Pane Body (Sidebar Tree in Full Mode, Responsive Stacked in Narrow / Compact Mode) */}
        <div
          className={`flex-1 min-h-0 flex ${
            compact ? 'flex-col gap-3' : 'flex-col md:flex-row gap-3 md:gap-5'
          }`}
        >
          {!compact ? (
            <aside className="w-full md:w-56 md:self-start max-h-48 md:max-h-full shrink-0 rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-3 space-y-1 overflow-y-auto">
              <button
                type="button"
                onClick={() => setSelectedFolder(null)}
                className={`w-full flex items-center justify-between gap-2 px-3 py-2 rounded-[12px] text-[12px] font-medium transition-colors ${
                  selectedFolder === null
                    ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome font-semibold shadow-[var(--aether-shadow-rest)]'
                    : 'text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
                }`}
              >
                <span className="truncate">{t('bookmarks.allBookmarks')}</span>
                <span className="font-mono text-[11px] tabular-nums opacity-75">{bookmarks.length}</span>
              </button>

              {folders.map((f) => {
                const isDefault = f === BOOKMARKS_BAR_FOLDER_ID;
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
                        void handleRenameFolder(f);
                      }}
                      className="flex items-center gap-1 p-1"
                    >
                      <input
                        autoFocus
                        aria-label={t('bookmarks.folderRename')}
                        value={renameFolderInput}
                        onChange={(e) => setRenameFolderInput(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === 'Escape') setRenamingFolder(null);
                        }}
                        className="flex-1 min-w-0 px-2 py-1 rounded-lg bg-chrome-bg border border-accent text-[11px] outline-none"
                      />
                      <button
                        type="submit"
                        className="px-2 py-1 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[11px] shrink-0"
                      >
                        {t('common.save')}
                      </button>
                      <button
                        type="button"
                        onClick={() => setRenamingFolder(null)}
                        className="px-1.5 py-1 rounded-lg bg-chrome-elevated text-chrome-muted hover:text-chrome text-[11px] shrink-0"
                      >
                        {t('common.cancel')}
                      </button>
                    </form>
                  );
                }

                return (
                  <div
                    key={f}
                    className={`group flex items-center justify-between gap-1 px-2.5 py-2 rounded-[12px] text-[12px] transition-colors ${
                      selectedFolder === f
                        ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome font-semibold shadow-[var(--aether-shadow-rest)]'
                        : 'text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
                    }`}
                  >
                    <button
                      type="button"
                      onClick={() => setSelectedFolder(f)}
                      className="flex-1 min-w-0 flex items-center gap-2 text-left"
                    >
                      <Folder className="w-3.5 h-3.5 shrink-0" />
                      <span className="truncate">{getFolderDisplay(f)}</span>
                    </button>
                    {isDeleting ? (
                      <div className="flex items-center gap-1 shrink-0">
                        <button
                          type="button"
                          onClick={() => void handleDeleteFolder(f)}
                          className="px-1.5 py-0.5 rounded bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[10px] font-semibold"
                        >
                          {t('common.confirm')}
                        </button>
                        <button
                          type="button"
                          onClick={() => setConfirmDeleteFolder(null)}
                          className="px-1 py-0.5 rounded bg-chrome-elevated text-[10px]"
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
                              onClick={() => {
                                setRenamingFolder(f);
                                setRenameFolderInput(f);
                              }}
                              className="p-0.5 rounded hover:bg-chrome-elevated text-chrome-muted hover:text-chrome"
                            >
                              <Edit2 className="w-3 h-3" />
                            </button>
                            <button
                              type="button"
                              aria-label={`${t('bookmarks.folderDelete')}: ${f}`}
                              title={t('bookmarks.folderDelete')}
                              onClick={() => setConfirmDeleteFolder(f)}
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
          ) : (
            <div className="flex items-center gap-2 shrink-0">
              <select
                aria-label={t('bookmarks.folder')}
                value={selectedFolder ?? ''}
                onChange={(e) => setSelectedFolder(e.target.value || null)}
                className="flex-1 min-w-0 px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-surface-low)] text-[12px] text-chrome outline-none"
              >
                <option value="">
                  {t('bookmarks.allBookmarks')} ({bookmarks.length})
                </option>
                {folders.map((f) => (
                  <option key={f} value={f}>
                    {getFolderDisplay(f)} ({folderCounts.get(f) ?? 0})
                  </option>
                ))}
              </select>
            </div>
          )}

          {/* Right Content Pane */}
          <div className="flex-1 min-w-0 flex flex-col gap-3 min-h-0">
            {/* Search & Bulk Actions */}
            <div className="flex flex-wrap items-center gap-2 shrink-0">
              <div className="flex items-center gap-2 flex-1 min-w-[160px] h-10 px-3.5 rounded-[12px] bg-[var(--aether-tonal-surface-low)] border border-transparent focus-within:bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] focus-within:border-accent focus-within:shadow-[var(--aether-shadow-rest)]">
                <Search className="w-4 h-4 text-chrome-muted shrink-0" />
                <input
                  value={search}
                  aria-label={t('bookmarks.searchPlaceholder')}
                  onChange={(e) => setSearch(e.target.value)}
                  placeholder={t('bookmarks.searchPlaceholder')}
                  className="flex-1 min-w-0 bg-transparent text-[13px] outline-none placeholder:text-chrome-muted"
                />
                {search && (
                  <button
                    type="button"
                    aria-label={t('common.clear')}
                    onClick={() => setSearch('')}
                    className="p-0.5 rounded-full hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
                  >
                    <X className="w-3.5 h-3.5" />
                  </button>
                )}
              </div>
              {visibleBookmarks.length > 0 && (
                <div className="flex items-center gap-1.5 shrink-0">
                  <button
                    type="button"
                    onClick={toggleSelectAll}
                    className="px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-[11px] font-medium tabular-nums"
                  >
                    {selectedIds.size > 0
                      ? `${t('bookmarks.clearSelection')} (${selectedIds.size})`
                      : t('bookmarks.selectAll')}
                  </button>
                  {selectedIds.size > 0 &&
                    (confirmBulkDelete ? (
                      <div className="inline-flex items-center gap-1">
                        <button
                          type="button"
                          onClick={() => void handleBulkDelete()}
                          className="px-2.5 py-2 rounded-[12px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[11px] font-semibold"
                        >
                          {t('common.confirm')} ({selectedIds.size})
                        </button>
                        <button
                          type="button"
                          onClick={() => setConfirmBulkDelete(false)}
                          className="px-2.5 py-2 rounded-[12px] bg-[var(--aether-tonal-surface-low)] text-[11px]"
                        >
                          {t('common.cancel')}
                        </button>
                      </div>
                    ) : (
                      <button
                        type="button"
                        onClick={() => setConfirmBulkDelete(true)}
                        className="inline-flex items-center gap-1 px-3 py-2 rounded-[12px] bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[11px] font-semibold"
                      >
                        <Trash2 className="w-3 h-3" />
                        {t('bookmarks.deleteSelected')} ({selectedIds.size})
                      </button>
                    ))}
                </div>
              )}
            </div>

            {/* Bulk Delete Undo Banner */}
            {deletedBulkUndo && deletedBulkUndo.length > 0 && (
              <div className="flex items-center justify-between gap-2 px-3.5 py-2.5 rounded-[14px] bg-[var(--aether-tonal-surface-low)] text-[12px] shrink-0">
                <span className="truncate text-chrome-secondary">
                  {t('bookmarks.deleteSelected')} ({deletedBulkUndo.length})
                </span>
                <button
                  type="button"
                  onClick={() => void handleUndoBulkDelete()}
                  className="inline-flex items-center gap-1 text-[var(--aether-tonal-teal)] font-semibold hover:underline shrink-0"
                >
                  <RotateCcw className="w-3.5 h-3.5" />
                  {t('common.undo')}
                </button>
              </div>
            )}

            {/* Add / Edit Form */}
            {(adding || editing) && (
              <form
                noValidate
                onSubmit={(e) => void handleSave(e)}
                className="p-4 rounded-[18px] bg-[var(--aether-tonal-surface-low)] space-y-3 shrink-0"
              >
                <div className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
                  {editing ? t('bookmarks.edit') : t('bookmarks.new')}
                </div>
                <div
                  className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-3'}`}
                >
                  <input
                    required
                    aria-label={t('bookmarks.titlePlaceholder')}
                    value={formTitle}
                    onChange={(e) => {
                      setFormTitle(e.target.value);
                      if (titleError) setTitleError('');
                    }}
                    placeholder={t('bookmarks.titlePlaceholder')}
                    className="px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] outline-none"
                  />
                  <input
                    required
                    aria-label="URL"
                    value={formUrl}
                    onChange={(e) => {
                      setFormUrl(e.target.value);
                      if (urlError) setUrlError('');
                    }}
                    placeholder="https://example.com"
                    className="px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] outline-none"
                  />
                  <input
                    aria-label={t('bookmarks.folderPlaceholder')}
                    value={formFolder}
                    onChange={(e) => setFormFolder(e.target.value)}
                    list="aether-bookmark-folders"
                    placeholder={t('bookmarks.folderPlaceholder')}
                    className="px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] outline-none"
                  />
                  <datalist id="aether-bookmark-folders">
                    {folders.map((f) => (
                      <option key={f} value={f} />
                    ))}
                  </datalist>
                </div>
                {(titleError || urlError) && (
                  <p className="text-[11px] text-[var(--aether-danger-fg)]">
                    {titleError || urlError}
                  </p>
                )}
                <div className="flex justify-end gap-2">
                  <button
                    type="button"
                    onClick={() => {
                      setAdding(false);
                      setEditing(null);
                      setUrlError('');
                      setTitleError('');
                    }}
                    className="px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px]"
                  >
                    {t('common.cancel')}
                  </button>
                  <button
                    type="submit"
                    className="px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold"
                  >
                    {t('common.save')}
                  </button>
                </div>
              </form>
            )}

            {/* List */}
            <div
              ref={bookmarksVirtual.containerRef}
              onScroll={bookmarksVirtual.onScroll}
              className="flex-1 overflow-y-auto min-h-0"
            >
              {filtered.length === 0 ? (
                <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] text-center py-14 px-6 space-y-3">
                  <div className="w-11 h-11 mx-auto rounded-[14px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
                    <BookmarkIcon className="w-5 h-5" />
                  </div>
                  <div className="text-[13.5px] font-semibold text-chrome">
                    {t('bookmarks.empty')}
                  </div>
                  {!search.trim() && (
                    <button
                      type="button"
                      onClick={() => {
                        setEditing(null);
                        setFormTitle('');
                        setFormUrl('https://');
                        setFormFolder(
                          selectedFolder === null ? BOOKMARKS_BAR_FOLDER_ID : selectedFolder
                        );
                        setUrlError('');
                        setTitleError('');
                        setAdding(true);
                      }}
                      className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95"
                    >
                      <Plus className="w-3.5 h-3.5" />
                      {t('bookmarks.new')}
                    </button>
                  )}
                </div>
              ) : (
                <div style={{ height: bookmarksVirtual.totalHeight, position: 'relative' }}>
                  <div
                    style={{ transform: `translateY(${bookmarksVirtual.offsetY}px)` }}
                    className="space-y-2"
                  >
                    {visibleBookmarks.map((bm) => {
                    const showIcon =
                      isSafeChromeImageSrc(bm.favicon) &&
                      !failedFavicons[bm.id];
                    const isChecked = selectedIds.has(bm.id);

                    return (
                      <div
                        key={bm.id}
                        draggable={canDragReorder}
                        onDragStart={() => setDraggedId(bm.id)}
                        onDragOver={(e) => {
                          if (!canDragReorder) return;
                          e.preventDefault();
                          if (dragOverId !== bm.id) setDragOverId(bm.id);
                        }}
                        onDragLeave={() => {
                          if (dragOverId === bm.id) setDragOverId(null);
                        }}
                        onDrop={(e) => {
                          e.preventDefault();
                          void handleDropReorder(bm.id);
                        }}
                        onDragEnd={() => {
                          setDraggedId(null);
                          setDragOverId(null);
                        }}
                        className={`group flex items-center gap-2.5 px-3.5 py-2.5 rounded-[14px] transition-colors ${
                          dragOverId === bm.id && draggedId !== bm.id
                            ? 'bg-[var(--aether-tonal-surface)] ring-2 ring-[var(--aether-tonal-indigo)]'
                            : isChecked
                              ? 'bg-[var(--aether-tonal-surface)] ring-2 ring-[var(--aether-tonal-indigo)]'
                              : 'bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)]'
                        } ${draggedId === bm.id ? 'opacity-50' : ''}`}
                      >
                        {canDragReorder && !compact && (
                          <GripVertical className="w-3.5 h-3.5 text-chrome-muted opacity-40 group-hover:opacity-100 cursor-grab shrink-0" />
                        )}
                        <Checkbox
                          checked={isChecked}
                          onChange={() => toggleSelect(bm.id)}
                          ariaLabel={bm.title}
                        />
                        <button
                          type="button"
                          onClick={(e) => openBookmark(bm.url, e.ctrlKey || e.metaKey)}
                          onAuxClick={(e) => {
                            if (e.button === 1) {
                              e.preventDefault();
                              openBookmark(bm.url, true);
                            }
                          }}
                          className="flex-1 min-w-0 flex items-center gap-2.5 text-left cursor-pointer"
                        >
                          {showIcon && bm.favicon ? (
                            <img
                              src={bm.favicon}
                              alt=""
                              className="w-4 h-4 rounded-sm shrink-0 object-contain"
                              onError={() =>
                                setFailedFavicons((prev) => ({ ...prev, [bm.id]: true }))
                              }
                            />
                          ) : (
                            <BookmarkIcon className="w-4 h-4 text-[var(--aether-warning-fg)] shrink-0" />
                          )}
                          <div className="flex-1 min-w-0">
                            <div className="text-[13px] font-medium truncate">{bm.title}</div>
                            <div className="text-[11px] text-chrome-muted truncate">{bm.url}</div>
                          </div>
                        </button>
                        {!compact && (
                          <span className="font-mono text-[11px] px-2 py-0.5 rounded-[8px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome-muted shadow-[var(--aether-shadow-rest)] shrink-0">
                            {getFolderDisplay(bm.folder || BOOKMARKS_BAR_FOLDER_ID)}
                          </span>
                        )}
                        <div
                          className={`flex items-center gap-0.5 shrink-0 ${
                            confirmDeleteId === bm.id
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
                              openBookmark(bm.url, true);
                            }}
                            className="p-1 rounded hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                          >
                            <ExternalLink className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            aria-label={t('bookmarks.copyUrl')}
                            title={t('bookmarks.copyUrl')}
                            onClick={(e) => {
                              e.stopPropagation();
                              void handleCopyUrl(bm.url);
                            }}
                            className="p-1 rounded hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                          >
                            <Copy className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            aria-label={t('common.edit')}
                            title={t('common.edit')}
                            onClick={(e) => {
                              e.stopPropagation();
                              setEditing(bm);
                              setAdding(false);
                              setFormTitle(bm.title);
                              setFormUrl(bm.url);
                              setFormFolder(bm.folder || BOOKMARKS_BAR_FOLDER_ID);
                              setUrlError('');
                              setTitleError('');
                            }}
                            className="p-1 rounded hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
                          >
                            <Edit2 className="w-3.5 h-3.5" />
                          </button>
                          {confirmDeleteId === bm.id ? (
                            <div
                              className="inline-flex items-center gap-1"
                              onClick={(e) => e.stopPropagation()}
                            >
                              <button
                                type="button"
                                onClick={async (e) => {
                                  e.stopPropagation();
                                  try {
                                    await api.bookmarks.remove(bm.id);
                                    setConfirmDeleteId(null);
                                    await refreshBookmarks();
                                  } catch {
                                    showToast(t('common.actionFailed'), 'error');
                                  }
                                }}
                                className="px-2 py-0.5 rounded bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[11px] font-medium hover:opacity-90"
                              >
                                {t('common.confirm')}
                              </button>
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  setConfirmDeleteId(null);
                                }}
                                className="px-2 py-0.5 rounded bg-chrome-elevated text-chrome-muted text-[11px] hover:text-chrome"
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
                                setConfirmDeleteId(bm.id);
                              }}
                              className="p-1 rounded hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                            >
                              <Trash2 className="w-3.5 h-3.5" />
                            </button>
                          )}
                        </div>
                      </div>
                    );
                  })}
                  </div>
                </div>
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
};
