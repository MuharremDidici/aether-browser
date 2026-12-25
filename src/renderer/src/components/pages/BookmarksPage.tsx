import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Bookmark as BookmarkIcon, Download, FolderPlus, Plus, Upload } from 'lucide-react';
import type { Bookmark } from '@shared/types';
import { BOOKMARKS_BAR_FOLDER_ID } from '@shared/constants';
import { useActiveTab, useApi, useBookmarks, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { useLatestRef } from '../../hooks/useLatestRef';
import { openUrlInBrowser } from '../../utils/navigation';
import { useVirtualList } from '../../hooks/useVirtualList';
import { normalizeHttpUrl } from '../../utils/urlValidation';
import { EmptyState } from '../ui/EmptyState';
import { PageHeader } from '../ui/PageHeader';
import { BookmarkForm, NewFolderForm } from './bookmarks/BookmarkForm';
import { BookmarksFolderSidebar } from './bookmarks/BookmarksFolderSidebar';
import { BookmarkRow } from './bookmarks/BookmarkRow';
import { BookmarksSearchBar } from './bookmarks/BookmarksSearchBar';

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
  const { activeTabId } = useActiveTab();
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
  const bookmarksRef = useLatestRef(bookmarks);
  const editingRef = useLatestRef(editing);
  const draggedIdRef = useLatestRef(draggedId);
  const dragOverIdRef = useLatestRef(dragOverId);
  const activeTabIdRef = useLatestRef(activeTabId);

  useEffect(
    () => () => {
      if (bulkUndoTimerRef.current !== null) window.clearTimeout(bulkUndoTimerRef.current);
    },
    []
  );

  useEffect(() => {
    const onStorage = (e: StorageEvent) => {
      if (e.key === CUSTOM_FOLDERS_STORAGE_KEY || e.key === null) {
        setCustomFolders(loadCustomFolders());
      }
    };
    window.addEventListener('storage', onStorage);
    return () => {
      window.removeEventListener('storage', onStorage);
    };
  }, []);

  useEffect(() => {
    if (editing && !bookmarks.some((b) => b.id === editing.id)) {
      setEditing(null);
      setFormTitle('');
      setFormUrl('');
      setUrlError('');
      setTitleError('');
    }
  }, [bookmarks, editing]);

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
      return !q || b.title.toLowerCase().includes(q) || b.url.toLowerCase().includes(q);
    });
  }, [bookmarks, search, selectedFolder]);

  useEffect(() => {
    const visibleIds = new Set(filtered.map((b) => b.id));
    setSelectedIds((prev) => {
      if (prev.size === 0) return prev;
      const next = new Set<string>();
      for (const id of prev) if (visibleIds.has(id)) next.add(id);
      return next.size === prev.size ? prev : next;
    });
    setConfirmBulkDelete(false);
  }, [filtered]);

  const getBookmarkKey = useCallback((bm: Bookmark) => bm.id, []);
  const bookmarksVirtual = useVirtualList<Bookmark>({
    items: filtered,
    itemHeight: 70,
    overscan: 4,
    getItemKey: getBookmarkKey,
  });
  const canDragReorder = !search.trim();
  const canDragReorderRef = useLatestRef(canDragReorder);

  const openAddForm = useCallback(() => {
    setEditing(null);
    setFormTitle('');
    setFormUrl('https://');
    setFormFolder(selectedFolder === null ? BOOKMARKS_BAR_FOLDER_ID : selectedFolder);
    setUrlError('');
    setTitleError('');
    setAdding(true);
  }, [selectedFolder]);

  const openBookmark = useCallback(
    (url: string, background = false) => {
      void openUrlInBrowser(api, url, {
        activeTabId: activeTabIdRef.current,
        background,
        onError: () => showToast(t('common.actionFailed'), 'error'),
      });
    },
    [api, activeTabIdRef, showToast, t]
  );

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    const titleVal = formTitle.trim();
    const validUrl = normalizeHttpUrl(formUrl, { allowAether: true });
    if (!titleVal) {
      setTitleError(t('bookmarks.titlePlaceholder'));
      return showToast(t('bookmarks.titlePlaceholder'), 'error');
    }
    setTitleError('');
    if (!validUrl) {
      setUrlError(t('bookmarks.invalidUrl'));
      return showToast(t('bookmarks.invalidUrl'), 'error');
    }
    setUrlError('');
    const folderVal = formFolder.trim() || BOOKMARKS_BAR_FOLDER_ID;
    try {
      if (editing) {
        await api.bookmarks.update(editing.id, { title: titleVal, url: validUrl, folder: folderVal });
        setFailedFavicons((prev) => {
          if (!prev[editing.id]) return prev;
          const next = { ...prev };
          delete next[editing.id];
          return next;
        });
        showToast(t('bookmarks.savedToast'), 'success');
      } else {
        await api.bookmarks.add({ title: titleVal, url: validUrl, folder: folderVal });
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
    if (!name) return setFolderError(t('bookmarks.folderNamePlaceholder'));
    if (isProtectedBarFolderName(name)) {
      setFolderError(t('bookmarks.barProtected'));
      return showToast(t('bookmarks.barProtected'), 'error');
    }
    const existingMatch = folders.find((f) => f.toLowerCase() === name.toLowerCase());
    if (existingMatch) {
      setFolderError('');
      setSelectedFolder(existingMatch);
      setFormFolder(existingMatch);
      setNewFolderName('');
      setCreatingFolder(false);
      return;
    }
    setFolderError('');
    setCustomFolders((prev) => {
      const next = prev.some((f) => f.toLowerCase() === name.toLowerCase())
        ? prev
        : [...prev, name];
      saveCustomFolders(next);
      return next;
    });
    setSelectedFolder(name);
    setFormFolder(name);
    setNewFolderName('');
    setCreatingFolder(false);
  };

  const handleRenameFolder = async (oldName: string) => {
    const nextName = renameFolderInput.trim();
    if (!nextName) return showToast(t('bookmarks.folderNamePlaceholder'), 'error');
    if (oldName === BOOKMARKS_BAR_FOLDER_ID || isProtectedBarFolderName(nextName)) {
      showToast(t('bookmarks.barProtected'), 'error');
      return setRenamingFolder(null);
    }
    if (nextName === oldName) return setRenamingFolder(null);
    const conflict = folders.some(
      (f) => f !== oldName && f.toLowerCase() === nextName.toLowerCase()
    );
    if (conflict) {
      showToast(t('common.actionFailed'), 'error');
      return;
    }
    try {
      await api.bookmarks.renameFolder(oldName, nextName);
      setCustomFolders((prev) => {
        const next = Array.from(new Set(prev.map((f) => (f === oldName ? nextName : f))));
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

  const handleDropReorder = useCallback(
    async (targetId: string) => {
      const currentDragged = draggedIdRef.current;
      if (!currentDragged || currentDragged === targetId || !canDragReorderRef.current) {
        setDraggedId(null);
        setDragOverId(null);
        return;
      }
      const allIds = bookmarksRef.current.map((b) => b.id);
      const fromIdx = allIds.indexOf(currentDragged);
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
    },
    [api, bookmarksRef, canDragReorderRef, draggedIdRef, refreshBookmarks, showToast, t]
  );

  const handleBulkDelete = async () => {
    const ids = Array.from(selectedIds);
    if (ids.length === 0) return;
    const idSet = new Set(ids);
    const snapshot = bookmarks.filter((b) => idSet.has(b.id));
    try {
      const failedIds = new Set<string>();
      for (let i = 0; i < ids.length; i += 20) {
        const chunk = ids.slice(i, i + 20);
        const results = await Promise.allSettled(chunk.map((id) => api.bookmarks.remove(id)));
        results.forEach((res, idx) => {
          const failedId = chunk[idx];
          if (res.status === 'rejected' && failedId) failedIds.add(failedId);
        });
      }
      const deletedSnapshot = snapshot.filter((b) => !failedIds.has(b.id));
      if (deletedSnapshot.length > 0) {
        const deletedIds = new Set(deletedSnapshot.map((b) => b.id));
        if (editing && deletedIds.has(editing.id)) {
          setEditing(null);
          setFormTitle('');
          setFormUrl('');
          setUrlError('');
          setTitleError('');
        }
        setDeletedBulkUndo(deletedSnapshot);
        if (bulkUndoTimerRef.current !== null) window.clearTimeout(bulkUndoTimerRef.current);
        bulkUndoTimerRef.current = window.setTimeout(() => {
          bulkUndoTimerRef.current = null;
          setDeletedBulkUndo(null);
        }, 6000);
      }
      setSelectedIds(failedIds);
      setConfirmBulkDelete(false);
      await refreshBookmarks();
      if (failedIds.size > 0) showToast(t('common.actionFailed'), 'error');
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
      const failedItems: Bookmark[] = [];
      for (let i = 0; i < toRestore.length; i += 20) {
        const chunk = toRestore.slice(i, i + 20);
        const results = await Promise.allSettled(
          chunk.map((bm) =>
            api.bookmarks.add({
              title: bm.title,
              url: bm.url,
              folder: bm.folder || BOOKMARKS_BAR_FOLDER_ID,
            })
          )
        );
        results.forEach((res, idx) => {
          const item = chunk[idx];
          if (res.status === 'rejected' && item) {
            failedItems.push(item);
          }
        });
      }
      await refreshBookmarks();
      if (failedItems.length > 0) {
        setDeletedBulkUndo(failedItems);
        showToast(t('common.actionFailed'), 'error');
      } else {
        showToast(t('bookmarks.savedToast'), 'success');
      }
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
      showToast(t('bookmarks.importTooLarge', { maxMb: 20 }), 'error');
      e.target.value = '';
      return;
    }
    try {
      const count = await api.bookmarks.importHtml(await file.text());
      await refreshBookmarks();
      showToast(`${t('bookmarks.importHtml')}: ${count}`, 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      e.target.value = '';
    }
  };

  const handleCopyUrl = useCallback(
    async (url: string) => {
      try {
        await navigator.clipboard.writeText(url);
        showToast(t('bookmarks.copyUrl'), 'success');
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [showToast, t]
  );

  const handleRowDragStart = useCallback((id: string) => setDraggedId(id), []);
  const handleRowDragOver = useCallback(
    (id: string, e: React.DragEvent) => {
      if (!canDragReorderRef.current) return;
      e.preventDefault();
      if (dragOverIdRef.current !== id) setDragOverId(id);
    },
    [canDragReorderRef, dragOverIdRef]
  );
  const handleRowDragLeave = useCallback(
    (id: string) => {
      if (dragOverIdRef.current === id) setDragOverId(null);
    },
    [dragOverIdRef]
  );
  const handleRowDrop = useCallback(
    (id: string, e: React.DragEvent) => {
      e.preventDefault();
      void handleDropReorder(id);
    },
    [handleDropReorder]
  );
  const handleRowDragEnd = useCallback(() => {
    setDraggedId(null);
    setDragOverId(null);
  }, []);
  const handleRowToggleSelect = useCallback((id: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);
  const handleRowFaviconError = useCallback((id: string) => {
    setFailedFavicons((prev) => (prev[id] ? prev : { ...prev, [id]: true }));
  }, []);
  const handleRowCopyUrl = useCallback(
    (url: string) => {
      void handleCopyUrl(url);
    },
    [handleCopyUrl]
  );
  const handleRowEdit = useCallback((bm: Bookmark) => {
    setEditing(bm);
    setAdding(false);
    setFormTitle(bm.title);
    setFormUrl(bm.url);
    setFormFolder(bm.folder || BOOKMARKS_BAR_FOLDER_ID);
    setUrlError('');
    setTitleError('');
  }, []);
  const handleRowRequestDelete = useCallback((id: string) => setConfirmDeleteId(id), []);
  const handleRowCancelDelete = useCallback(() => setConfirmDeleteId(null), []);
  const handleRowConfirmDelete = useCallback(
    async (id: string) => {
      try {
        await api.bookmarks.remove(id);
        setConfirmDeleteId(null);
        if (editingRef.current?.id === id) {
          setEditing(null);
          setFormTitle('');
          setFormUrl('');
          setUrlError('');
          setTitleError('');
        }
        await refreshBookmarks();
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [api, editingRef, refreshBookmarks, showToast, t]
  );

  const allFilteredSelected =
    filtered.length > 0 && filtered.every((b) => selectedIds.has(b.id));

  return (
    <div className={`h-full flex flex-col bg-[var(--aether-tonal-surface-lowest)] text-chrome ${compact ? 'p-3' : 'p-4 sm:p-6'}`}>
      <a
        href="#bookmarks-main-content"
        className="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:start-2 focus:z-toast focus:px-3 focus:py-1.5 focus:rounded-ae-lg focus:bg-[var(--aether-tonal-indigo)] focus:text-[var(--aether-tonal-on-indigo)] focus:text-caption focus:font-semibold focus:shadow-ae-raised"
      >
        {t('common.skipToContent')}
      </a>
      <div className={`${compact ? 'w-full' : 'max-w-[1320px] mx-auto w-full'} flex flex-col h-full gap-4 min-h-0`}>
        <PageHeader
          compact={compact}
          icon={<BookmarkIcon className="w-4 h-4" />}
          title={t('bookmarks.title')}
          badge={
            <span className="px-2.5 py-0.5 rounded-full bg-tonal-surface-low text-micro font-mono text-tonal-teal tabular-nums">
              {bookmarks.length}
            </span>
          }
          actions={
            <>
              <button type="button" onClick={openAddForm} className="aether-btn-primary px-3.5 py-2">
                <Plus className="w-3.5 h-3.5" />
                {t('common.add')}
              </button>
              <button
                type="button"
                onClick={() => setCreatingFolder((v) => !v)}
                aria-label={t('bookmarks.folderNew')}
                title={t('bookmarks.folderNew')}
                className="p-2 rounded-ae-lg bg-tonal-surface-low hover:bg-tonal-surface text-chrome-secondary hover:text-chrome transition-colors"
              >
                <FolderPlus className="w-3.5 h-3.5" />
              </button>
              <button
                type="button"
                onClick={() => void handleExport()}
                aria-label={t('bookmarks.exportHtml')}
                title={t('bookmarks.exportHtml')}
                className="p-2 rounded-ae-lg bg-tonal-surface-low hover:bg-tonal-surface text-chrome-secondary hover:text-chrome transition-colors"
              >
                <Download className="w-3.5 h-3.5" />
              </button>
              <button
                type="button"
                onClick={() => fileInputRef.current?.click()}
                aria-label={t('bookmarks.importHtml')}
                title={t('bookmarks.importHtml')}
                className="p-2 rounded-ae-lg bg-tonal-surface-low hover:bg-tonal-surface text-chrome-secondary hover:text-chrome transition-colors"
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
            </>
          }
        />

        {creatingFolder && (
          <NewFolderForm
            newFolderName={newFolderName}
            folderError={folderError}
            onChangeName={(val) => {
              setNewFolderName(val);
              if (folderError) setFolderError('');
            }}
            onSubmit={handleCreateFolder}
            onCancel={() => {
              setCreatingFolder(false);
              setFolderError('');
            }}
            t={t}
          />
        )}

        <div className={`flex-1 min-h-0 flex ${compact ? 'flex-col gap-3' : 'flex-col md:flex-row gap-3 md:gap-5'}`}>
          <BookmarksFolderSidebar
            compact={compact}
            defaultFolderId={BOOKMARKS_BAR_FOLDER_ID}
            totalCount={bookmarks.length}
            folders={folders}
            folderCounts={folderCounts}
            selectedFolder={selectedFolder}
            renamingFolder={renamingFolder}
            renameFolderInput={renameFolderInput}
            confirmDeleteFolder={confirmDeleteFolder}
            getFolderDisplay={getFolderDisplay}
            onSelectFolder={setSelectedFolder}
            onStartRename={(f) => {
              setRenamingFolder(f);
              setRenameFolderInput(f);
            }}
            onRenameInputChange={setRenameFolderInput}
            onRenameSubmit={(f) => void handleRenameFolder(f)}
            onCancelRename={() => setRenamingFolder(null)}
            onRequestDelete={setConfirmDeleteFolder}
            onConfirmDelete={(f) => void handleDeleteFolder(f)}
            onCancelDelete={() => setConfirmDeleteFolder(null)}
            t={t}
          />

          <div
            id="bookmarks-main-content"
            tabIndex={-1}
            className="flex-1 min-w-0 flex flex-col gap-3 min-h-0 focus:outline-none"
          >
            <BookmarksSearchBar
              search={search}
              visibleCount={filtered.length}
              selectedCount={selectedIds.size}
              confirmBulkDelete={confirmBulkDelete}
              deletedBulkUndo={deletedBulkUndo}
              onSearchChange={setSearch}
              onToggleSelectAll={() => {
                if (allFilteredSelected || selectedIds.size > 0) {
                  setSelectedIds(new Set());
                  setConfirmBulkDelete(false);
                } else {
                  setSelectedIds(new Set(filtered.map((b) => b.id)));
                }
              }}
              onRequestBulkDelete={() => setConfirmBulkDelete(true)}
              onConfirmBulkDelete={() => void handleBulkDelete()}
              onCancelBulkDelete={() => setConfirmBulkDelete(false)}
              onUndoBulkDelete={() => void handleUndoBulkDelete()}
              t={t}
            />

            {(adding || editing) && (
              <BookmarkForm
                compact={compact}
                isEditing={Boolean(editing)}
                formTitle={formTitle}
                formUrl={formUrl}
                formFolder={formFolder}
                folders={folders}
                titleError={titleError}
                urlError={urlError}
                onTitleChange={(val) => {
                  setFormTitle(val);
                  if (titleError) setTitleError('');
                }}
                onUrlChange={(val) => {
                  setFormUrl(val);
                  if (urlError) setUrlError('');
                }}
                onFolderChange={setFormFolder}
                onSubmit={(e) => void handleSave(e)}
                onCancel={() => {
                  setAdding(false);
                  setEditing(null);
                  setUrlError('');
                  setTitleError('');
                }}
                t={t}
              />
            )}

            <div
              ref={bookmarksVirtual.containerRef}
              onScroll={bookmarksVirtual.onScroll}
              className="flex-1 overflow-y-auto min-h-0"
            >
              {filtered.length === 0 ? (
                <div className="rounded-ae-2xl bg-tonal-surface-low">
                  <EmptyState
                    icon={<BookmarkIcon className="w-5 h-5" />}
                    title={t('bookmarks.empty')}
                    action={
                      !search.trim() ? (
                        <button
                          type="button"
                          onClick={openAddForm}
                          className="aether-btn-primary px-3.5 py-2"
                        >
                          <Plus className="w-3.5 h-3.5" />
                          {t('bookmarks.new')}
                        </button>
                      ) : undefined
                    }
                  />
                </div>
              ) : (
                <div style={{ height: bookmarksVirtual.totalHeight, position: 'relative' }}>
                  <div style={{ transform: `translateY(${bookmarksVirtual.offsetY}px)` }}>
                    {bookmarksVirtual.visibleItems.map(({ item: bm, index }) => (
                      <div
                        key={bm.id}
                        ref={(el) => bookmarksVirtual.measureElement?.(index, el)}
                        className="pb-2"
                      >
                        <BookmarkRow
                          bm={bm}
                          compact={compact}
                          canDragReorder={canDragReorder}
                          isChecked={selectedIds.has(bm.id)}
                          isDragged={draggedId === bm.id}
                          isDragOver={dragOverId === bm.id}
                          faviconFailed={Boolean(failedFavicons[bm.id])}
                          confirmDelete={confirmDeleteId === bm.id}
                          folderDisplay={getFolderDisplay(bm.folder || BOOKMARKS_BAR_FOLDER_ID)}
                          onDragStart={handleRowDragStart}
                          onDragOver={handleRowDragOver}
                          onDragLeave={handleRowDragLeave}
                          onDrop={handleRowDrop}
                          onDragEnd={handleRowDragEnd}
                          onToggleSelect={handleRowToggleSelect}
                          onOpen={openBookmark}
                          onFaviconError={handleRowFaviconError}
                          onCopyUrl={handleRowCopyUrl}
                          onEdit={handleRowEdit}
                          onRequestDelete={handleRowRequestDelete}
                          onConfirmDelete={handleRowConfirmDelete}
                          onCancelDelete={handleRowCancelDelete}
                          t={t}
                        />
                      </div>
                    ))}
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
