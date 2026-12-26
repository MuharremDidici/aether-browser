import { useEffect, useMemo, useState } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { Bookmark } from '@shared/types';
import { BOOKMARKS_BAR_FOLDER_ID } from '@shared/constants';
import {
  CUSTOM_FOLDERS_STORAGE_KEY,
  loadCustomFolders,
  saveCustomFolders,
} from './bookmarkStorage';

interface UseBookmarksFolderStateParams {
  api: AetherAPI;
  bookmarks: Bookmark[];
  refreshBookmarks: () => Promise<void>;
  setFormFolder: (folder: string) => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export function useBookmarksFolderState({
  api,
  bookmarks,
  refreshBookmarks,
  setFormFolder,
  showToast,
  t,
}: UseBookmarksFolderStateParams) {
  const [selectedFolder, setSelectedFolder] = useState<string | null>(null);
  const [customFolders, setCustomFolders] = useState<string[]>(() => loadCustomFolders());
  const [creatingFolder, setCreatingFolder] = useState(false);
  const [newFolderName, setNewFolderName] = useState('');
  const [folderError, setFolderError] = useState('');
  const [renamingFolder, setRenamingFolder] = useState<string | null>(null);
  const [renameFolderInput, setRenameFolderInput] = useState('');
  const [confirmDeleteFolder, setConfirmDeleteFolder] = useState<string | null>(null);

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

  return {
    selectedFolder,
    setSelectedFolder,
    creatingFolder,
    setCreatingFolder,
    newFolderName,
    setNewFolderName,
    folderError,
    setFolderError,
    renamingFolder,
    setRenamingFolder,
    renameFolderInput,
    setRenameFolderInput,
    confirmDeleteFolder,
    setConfirmDeleteFolder,
    getFolderDisplay,
    folders,
    folderCounts,
    handleCreateFolder,
    handleRenameFolder,
    handleDeleteFolder,
  };
}
