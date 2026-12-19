import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Bookmark as BookmarkIcon, Download, FolderPlus, Plus, Upload } from 'lucide-react';
import type { Bookmark } from '@shared/types';
import * as sharedConstants from '@shared/constants';
import { useApi, useBookmarks, useTabsCore, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { openUrlInBrowser } from '../../utils/navigation';
import { useVirtualList } from '../../hooks/useVirtualList';
import { normalizeQuickDialUrl as validateBookmarkUrl } from './newtab/ntpTypes';
import { BookmarkForm, NewFolderForm } from './bookmarks/BookmarkForm';
import { BookmarksFolderSidebar } from './bookmarks/BookmarksFolderSidebar';
import { BookmarkRow } from './bookmarks/BookmarkRow';
import { BookmarksSearchBar } from './bookmarks/BookmarksSearchBar';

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

  useEffect(
    () => () => {
      if (bulkUndoTimerRef.current !== null) window.clearTimeout(bulkUndoTimerRef.current);
    },
    []
  );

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

  const bookmarksVirtual = useVirtualList<Bookmark>({ items: filtered, itemHeight: 62, overscan: 4 });
  const visibleBookmarks = useMemo(
    () => bookmarksVirtual.visibleItems.map((entry) => entry.item),
    [bookmarksVirtual.visibleItems]
  );
  const canDragReorder = !search.trim();

  const openAddForm = () => {
    setEditing(null);
    setFormTitle('');
    setFormUrl('https://');
    setFormFolder(selectedFolder === null ? BOOKMARKS_BAR_FOLDER_ID : selectedFolder);
    setUrlError('');
    setTitleError('');
    setAdding(true);
  };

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
    if (!nextName) return showToast(t('bookmarks.folderNamePlaceholder'), 'error');
    if (oldName === BOOKMARKS_BAR_FOLDER_ID || isProtectedBarFolderName(nextName)) {
      showToast(t('bookmarks.barProtected'), 'error');
      return setRenamingFolder(null);
    }
    if (nextName === oldName) return setRenamingFolder(null);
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

  const handleDropReorder = async (targetId: string) => {
    if (!draggedId || draggedId === targetId || !canDragReorder) {
      setDraggedId(null);
      return setDragOverId(null);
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
      for (let i = 0; i < toRestore.length; i += 20) {
        const chunk = toRestore.slice(i, i + 20);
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
      const count = await api.bookmarks.importHtml(await file.text());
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

  const allVisibleSelected =
    visibleBookmarks.length > 0 && visibleBookmarks.every((b) => selectedIds.has(b.id));

  return (
    <div className={`h-full flex flex-col bg-[var(--aether-tonal-surface-lowest)] text-chrome ${compact ? 'p-3' : 'p-6 sm:p-8'}`}>
      <div className={`${compact ? 'w-full' : 'max-w-5xl mx-auto w-full'} flex flex-col h-full gap-4 min-h-0`}>
        <div className="flex flex-wrap items-center justify-between gap-2.5 shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="w-9 h-9 rounded-r-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center shrink-0">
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
            <button type="button" onClick={openAddForm} className="aether-btn-primary px-3.5 py-2 rounded-r-lg text-[12px]">
              <Plus className="w-3.5 h-3.5" />
              {t('common.add')}
            </button>
            <button
              type="button"
              onClick={() => setCreatingFolder((v) => !v)}
              aria-label={t('bookmarks.folderNew')}
              title={t('bookmarks.folderNew')}
              className="p-2 rounded-r-lg bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome transition-colors"
            >
              <FolderPlus className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={() => void handleExport()}
              aria-label={t('bookmarks.exportHtml')}
              title={t('bookmarks.exportHtml')}
              className="p-2 rounded-r-lg bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome transition-colors"
            >
              <Download className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={() => fileInputRef.current?.click()}
              aria-label={t('bookmarks.importHtml')}
              title={t('bookmarks.importHtml')}
              className="p-2 rounded-r-lg bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome transition-colors"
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

          <div className="flex-1 min-w-0 flex flex-col gap-3 min-h-0">
            <BookmarksSearchBar
              search={search}
              visibleCount={visibleBookmarks.length}
              selectedCount={selectedIds.size}
              confirmBulkDelete={confirmBulkDelete}
              deletedBulkUndo={deletedBulkUndo}
              onSearchChange={setSearch}
              onToggleSelectAll={() => {
                if (allVisibleSelected || selectedIds.size > 0) {
                  setSelectedIds(new Set());
                  setConfirmBulkDelete(false);
                } else {
                  setSelectedIds(new Set(visibleBookmarks.map((b) => b.id)));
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
                <div className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] text-center py-14 px-6 space-y-3">
                  <div className="w-11 h-11 mx-auto rounded-r-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
                    <BookmarkIcon className="w-5 h-5" />
                  </div>
                  <div className="text-[13.5px] font-semibold text-chrome">{t('bookmarks.empty')}</div>
                  {!search.trim() && (
                    <button
                      type="button"
                      onClick={openAddForm}
                      className="aether-btn-primary inline-flex items-center gap-1.5 px-3.5 py-2 rounded-r-lg text-[12px]"
                    >
                      <Plus className="w-3.5 h-3.5" />
                      {t('bookmarks.new')}
                    </button>
                  )}
                </div>
              ) : (
                <div style={{ height: bookmarksVirtual.totalHeight, position: 'relative' }}>
                  <div style={{ transform: `translateY(${bookmarksVirtual.offsetY}px)` }} className="space-y-2">
                    {visibleBookmarks.map((bm) => (
                      <BookmarkRow
                        key={bm.id}
                        bm={bm}
                        compact={compact}
                        canDragReorder={canDragReorder}
                        isChecked={selectedIds.has(bm.id)}
                        isDragged={draggedId === bm.id}
                        isDragOver={dragOverId === bm.id}
                        faviconFailed={Boolean(failedFavicons[bm.id])}
                        confirmDelete={confirmDeleteId === bm.id}
                        folderDisplay={getFolderDisplay(bm.folder || BOOKMARKS_BAR_FOLDER_ID)}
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
                        onToggleSelect={() =>
                          setSelectedIds((prev) => {
                            const next = new Set(prev);
                            if (next.has(bm.id)) next.delete(bm.id);
                            else next.add(bm.id);
                            return next;
                          })
                        }
                        onOpen={(bg) => openBookmark(bm.url, bg)}
                        onFaviconError={() => setFailedFavicons((prev) => ({ ...prev, [bm.id]: true }))}
                        onCopyUrl={() => void handleCopyUrl(bm.url)}
                        onEdit={() => {
                          setEditing(bm);
                          setAdding(false);
                          setFormTitle(bm.title);
                          setFormUrl(bm.url);
                          setFormFolder(bm.folder || BOOKMARKS_BAR_FOLDER_ID);
                          setUrlError('');
                          setTitleError('');
                        }}
                        onRequestDelete={() => setConfirmDeleteId(bm.id)}
                        onConfirmDelete={async () => {
                          try {
                            await api.bookmarks.remove(bm.id);
                            setConfirmDeleteId(null);
                            await refreshBookmarks();
                          } catch {
                            showToast(t('common.actionFailed'), 'error');
                          }
                        }}
                        onCancelDelete={() => setConfirmDeleteId(null)}
                        t={t}
                      />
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
