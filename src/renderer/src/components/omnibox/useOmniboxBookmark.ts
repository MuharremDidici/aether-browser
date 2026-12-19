import { useCallback, useEffect, useMemo, useState } from 'react';
import { BOOKMARKS_BAR_FOLDER_ID } from '@shared/constants';
import type { AetherAPI } from '@shared/ipc';
import type { Bookmark, Tab } from '@shared/types';
import type { ActivePopover } from '../../store/types';

interface UseOmniboxBookmarkParams {
  api: AetherAPI;
  activeTab: Tab | null;
  isWebPage: boolean;
  bookmarks: Bookmark[];
  refreshBookmarks: () => Promise<void>;
  inputRef: React.RefObject<HTMLInputElement | null>;
  isDirtyRef: React.MutableRefObject<boolean>;
  suppressInlineRef: React.MutableRefObject<boolean>;
  cancelPendingBlur: () => void;
  setInputValue: React.Dispatch<React.SetStateAction<string>>;
  setIsEditing: React.Dispatch<React.SetStateAction<boolean>>;
  setOmniboxDropdownOpen: (open: boolean) => void;
  setActivePopover: (p: ActivePopover) => void;
  setPageActionsOpen: React.Dispatch<React.SetStateAction<boolean>>;
  setBookmarkPopoverOpen: React.Dispatch<React.SetStateAction<boolean>>;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export function useOmniboxBookmark({
  api,
  activeTab,
  isWebPage,
  bookmarks,
  refreshBookmarks,
  inputRef,
  isDirtyRef,
  suppressInlineRef,
  cancelPendingBlur,
  setInputValue,
  setIsEditing,
  setOmniboxDropdownOpen,
  setActivePopover,
  setPageActionsOpen,
  setBookmarkPopoverOpen,
  showToast,
  t,
}: UseOmniboxBookmarkParams) {
  const [bookmarkPending, setBookmarkPending] = useState(false);
  const [bmTitle, setBmTitle] = useState('');
  const [bmFolder, setBmFolder] = useState(BOOKMARKS_BAR_FOLDER_ID);

  const existingBookmark = useMemo(
    () => (activeTab && isWebPage ? bookmarks.find((b) => b.url === activeTab.url) ?? null : null),
    [bookmarks, activeTab, isWebPage]
  );
  const isBookmarked = Boolean(existingBookmark);
  const bookmarkFolders = useMemo(() => {
    const set = new Set<string>([BOOKMARKS_BAR_FOLDER_ID]);
    for (const b of bookmarks) set.add(b.folder || BOOKMARKS_BAR_FOLDER_ID);
    return Array.from(set);
  }, [bookmarks]);

  useEffect(() => {
    setBookmarkPopoverOpen(false);
    setPageActionsOpen(false);
  }, [activeTab?.id, activeTab?.url, setBookmarkPopoverOpen, setPageActionsOpen]);

  const handleOpenBookmarkPopover = useCallback(async () => {
    if (!activeTab || !isWebPage) return;
    cancelPendingBlur();
    setOmniboxDropdownOpen(false);
    setPageActionsOpen(false);
    setActivePopover('none');
    if (existingBookmark) {
      setBmTitle(existingBookmark.title);
      setBmFolder(existingBookmark.folder || BOOKMARKS_BAR_FOLDER_ID);
      setBookmarkPopoverOpen(true);
      return;
    }
    setBookmarkPending(true);
    try {
      const defaultTitle = activeTab.title || activeTab.url;
      await api.bookmarks.add({
        title: defaultTitle,
        url: activeTab.url,
        favicon: activeTab.favicon,
        folder: BOOKMARKS_BAR_FOLDER_ID,
      });
      await refreshBookmarks();
      setBmTitle(defaultTitle);
      setBmFolder(BOOKMARKS_BAR_FOLDER_ID);
      setBookmarkPopoverOpen(true);
      showToast(t('toolbar.bookmarkPage'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBookmarkPending(false);
    }
  }, [
    activeTab,
    isWebPage,
    existingBookmark,
    api,
    refreshBookmarks,
    showToast,
    t,
    cancelPendingBlur,
    setOmniboxDropdownOpen,
    setPageActionsOpen,
    setActivePopover,
    setBookmarkPopoverOpen,
  ]);

  useEffect(() => {
    const onOpenBookmark = (e: Event) => {
      if (!activeTab || !isWebPage) return;
      e.preventDefault();
      void handleOpenBookmarkPopover();
    };
    const onFocusSearch = () => {
      cancelPendingBlur();
      isDirtyRef.current = true;
      suppressInlineRef.current = true;
      setInputValue((prev) => (prev.startsWith('?') ? prev : '? '));
      setIsEditing(true);
      setOmniboxDropdownOpen(true);
      window.requestAnimationFrame(() => {
        const el = inputRef.current;
        if (!el) return;
        el.focus();
        el.setSelectionRange(el.value.length, el.value.length);
      });
    };
    window.addEventListener('aether:open-bookmark-popover', onOpenBookmark);
    window.addEventListener('aether:focus-omnibox-search', onFocusSearch);
    return () => {
      window.removeEventListener('aether:open-bookmark-popover', onOpenBookmark);
      window.removeEventListener('aether:focus-omnibox-search', onFocusSearch);
    };
  }, [
    activeTab,
    isWebPage,
    handleOpenBookmarkPopover,
    cancelPendingBlur,
    inputRef,
    isDirtyRef,
    suppressInlineRef,
    setInputValue,
    setIsEditing,
    setOmniboxDropdownOpen,
  ]);

  const handleSaveBookmark = useCallback(
    async (folderOverride?: string) => {
      if (!existingBookmark) {
        setBookmarkPopoverOpen(false);
        return;
      }
      try {
        await api.bookmarks.update(existingBookmark.id, {
          title: bmTitle.trim() || existingBookmark.title,
          folder: (folderOverride ?? bmFolder).trim() || BOOKMARKS_BAR_FOLDER_ID,
        });
        await refreshBookmarks();
        setBookmarkPopoverOpen(false);
        showToast(t('bookmarks.savedToast'), 'success');
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [api, existingBookmark, bmTitle, bmFolder, refreshBookmarks, setBookmarkPopoverOpen, showToast, t]
  );

  const handleRemoveBookmark = useCallback(async () => {
    if (!existingBookmark) return;
    try {
      await api.bookmarks.remove(existingBookmark.id);
      await refreshBookmarks();
      setBookmarkPopoverOpen(false);
      showToast(t('toolbar.removeBookmark'), 'info');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  }, [api, existingBookmark, refreshBookmarks, setBookmarkPopoverOpen, showToast, t]);

  return {
    bookmarkPending,
    bmTitle,
    setBmTitle,
    bmFolder,
    setBmFolder,
    existingBookmark,
    isBookmarked,
    bookmarkFolders,
    handleOpenBookmarkPopover,
    handleSaveBookmark,
    handleRemoveBookmark,
  };
}
