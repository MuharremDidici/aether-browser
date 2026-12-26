import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  Bookmark as BookmarkIcon,
  ChevronDown,
  ChevronsRight,
  Folder,
  FolderOpen,
} from 'lucide-react';
import { BOOKMARKS_BAR_FOLDER_ID } from '@shared/constants';
import type { Bookmark } from '@shared/types';
import {
  useActiveTabIdSelector,
  useApi,
  useBookmarks,
  useOverlayActions,
  useTabsActions,
  useToast,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { useModalInert } from '../hooks/useModalInert';
import { fireAndForgetIpc } from '../utils/ipcHelpers';
import { normalizeHttpUrl } from '../utils/urlValidation';
import { AnchoredPopover } from './AnchoredPopover';
import { BookmarksBarContextMenu, BookmarksBarEditModal } from './BookmarksBarOverlays';
import { SiteFavicon } from './chrome/SiteFavicon';
import { Button, ChromeIcon } from './ui';

export function validateBookmarkUrl(raw: string): string | null {
  return normalizeHttpUrl(raw, { allowAether: true });
}

const BookmarkFavicon: React.FC<{
  src?: string;
  url?: string;
  title?: string;
  className?: string;
}> = ({
  src,
  url,
  title,
  className = 'w-3.5 h-3.5 rounded-ae-sm shrink-0',
}) => (
  <SiteFavicon
    src={src}
    url={url}
    title={title}
    size="sm"
    className={`${className} object-contain`}
    fallback={<ChromeIcon icon={BookmarkIcon} className="w-3 h-3 text-accent shrink-0" />}
  />
);

export const BookmarksBar: React.FC = React.memo(() => {
  const api = useApi();
  const activeTabId = useActiveTabIdSelector();
  const { openInternalPage } = useTabsActions();
  const { bookmarks, refreshBookmarks } = useBookmarks();
  const { registerDismissHandler } = useOverlayActions();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [ctxMenu, setCtxMenu] = useState<{ bm: Bookmark; x: number; y: number } | null>(null);
  const [clampedCtxPos, setClampedCtxPos] = useState<{ left: number; top: number } | null>(null);
  const [overflowOpen, setOverflowOpen] = useState(false);
  const [openFolder, setOpenFolder] = useState<string | null>(null);
  const [editingBm, setEditingBm] = useState<Bookmark | null>(null);
  const [editTitle, setEditTitle] = useState('');
  const [editUrl, setEditUrl] = useState('');
  const [editFolder, setEditFolder] = useState(BOOKMARKS_BAR_FOLDER_ID);
  const [editUrlError, setEditUrlError] = useState('');

  const barRef = useRef<HTMLDivElement>(null);
  const measureRef = useRef<HTMLDivElement>(null);
  const allBookmarksRef = useRef<HTMLDivElement>(null);
  const overflowBtnRef = useRef<HTMLButtonElement>(null);
  const openFolderRef = useRef<HTMLElement | null>(null);
  const folderBtnRefs = useRef<Record<string, HTMLButtonElement | null>>({});
  const ctxMenuRef = useRef<HTMLDivElement>(null);
  const ctxActionBusyRef = useRef(false);

  useFocusTrap(Boolean(ctxMenu), ctxMenuRef, {
    onEscape: () => setCtxMenu(null),
  });
  useModalInert(Boolean(ctxMenu), ctxMenuRef);

  useEffect(() => {
    if (!registerDismissHandler) return;
    return registerDismissHandler(() => {
      setOverflowOpen(false);
      setOpenFolder(null);
      setCtxMenu(null);
      setEditingBm(null);
      setEditUrlError('');
    });
  }, [registerDismissHandler]);

  useLayoutEffect(() => {
    if (!ctxMenu) {
      setClampedCtxPos(null);
      return;
    }
    const el = ctxMenuRef.current;
    if (!el || typeof window === 'undefined') return;
    const r = el.getBoundingClientRect();
    const vw = window.innerWidth || 1280;
    const vh = window.innerHeight || 800;
    setClampedCtxPos({
      left: Math.max(8, Math.min(ctxMenu.x, vw - r.width - 8)),
      top: Math.max(8, Math.min(ctxMenu.y, vh - r.height - 8)),
    });
  }, [ctxMenu]);

  const allBarBookmarks = useMemo(
    () => bookmarks.filter((b) => b.folder === BOOKMARKS_BAR_FOLDER_ID || !b.folder),
    [bookmarks]
  );

  const folderNames = useMemo(() => {
    const names = new Set<string>();
    for (const b of bookmarks) {
      const f = (b.folder || '').trim();
      if (f && f !== BOOKMARKS_BAR_FOLDER_ID) {
        names.add(f);
      }
    }
    return Array.from(names);
  }, [bookmarks]);

  const folderBookmarks = useMemo(
    () => (openFolder ? bookmarks.filter((b) => (b.folder || '').trim() === openFolder) : []),
    [bookmarks, openFolder]
  );

  const totalBarItems = allBarBookmarks.length + folderNames.length;
  const [visibleCount, setVisibleCount] = useState<number>(totalBarItems);

  const recomputeVisibleCount = useCallback(() => {
    const barEl = barRef.current;
    const measureEl = measureRef.current;
    if (!barEl || !measureEl) {
      setVisibleCount(totalBarItems);
      return;
    }
    const barWidth = barEl.clientWidth;
    if (barWidth <= 0) return;

    const rightWidth = allBookmarksRef.current?.offsetWidth ?? 110;
    const bookmarkEls = Array.from(
      measureEl.querySelectorAll<HTMLElement>('[data-measure-kind="bookmark"]')
    );
    const folderEls = Array.from(
      measureEl.querySelectorAll<HTMLElement>('[data-measure-kind="folder"]')
    );
    const itemWidths = [
      ...bookmarkEls.map((el) => el.offsetWidth || 100),
      ...folderEls.map((el) => el.offsetWidth || 100),
    ];
    const gap = 4;
    const horizontalChrome = 28;
    const moreBtnReserve = 52;
    const availWithoutMore = Math.max(0, barWidth - horizontalChrome - rightWidth);
    const availWithMore = Math.max(0, availWithoutMore - moreBtnReserve);

    let totalAll = 0;
    for (let i = 0; i < itemWidths.length; i++) {
      totalAll += (i > 0 ? gap : 0) + itemWidths[i]!;
    }
    if (totalAll <= availWithoutMore) {
      setVisibleCount(itemWidths.length);
      return;
    }

    let used = 0;
    let count = 0;
    for (let i = 0; i < itemWidths.length; i++) {
      const w = itemWidths[i]!;
      const nextUsed = used + (i > 0 ? gap : 0) + w;
      if (nextUsed > availWithMore) break;
      used = nextUsed;
      count++;
    }
    setVisibleCount(count);
  }, [totalBarItems]);

  useEffect(() => {
    recomputeVisibleCount();
    const barEl = barRef.current;
    if (!barEl) return;
    const ro =
      typeof ResizeObserver !== 'undefined'
        ? new ResizeObserver(() => recomputeVisibleCount())
        : null;
    ro?.observe(barEl);
    window.addEventListener('resize', recomputeVisibleCount);
    return () => {
      ro?.disconnect();
      window.removeEventListener('resize', recomputeVisibleCount);
    };
  }, [recomputeVisibleCount, bookmarks]);

  const clampedVisibleCount = Math.min(visibleCount, totalBarItems);
  const visibleBookmarkCount = Math.min(clampedVisibleCount, allBarBookmarks.length);
  const visibleFolderCount = Math.max(0, clampedVisibleCount - allBarBookmarks.length);
  const barBookmarks = allBarBookmarks.slice(0, visibleBookmarkCount);
  const overflowBookmarks = allBarBookmarks.slice(visibleBookmarkCount);
  const barFolders = folderNames.slice(0, visibleFolderCount);
  const overflowFolders = folderNames.slice(visibleFolderCount);
  const totalOverflowCount = overflowBookmarks.length + overflowFolders.length;

  useEffect(() => {
    if (totalOverflowCount === 0 && overflowOpen) {
      setOverflowOpen(false);
    }
  }, [totalOverflowCount, overflowOpen]);

  useEffect(() => {
    if (!openFolder) {
      openFolderRef.current = null;
      return;
    }
    openFolderRef.current = folderBtnRefs.current[openFolder] ?? overflowBtnRef.current;
  }, [openFolder, visibleFolderCount]);

  const handleOpenBackground = useCallback(
    (url: string) => {
      fireAndForgetIpc(api.tabs.create({ url, activate: false }), {
        label: 'BookmarksBar.openBackground',
      });
    },
    [api]
  );

  const handleBookmarkClick = useCallback(
    (e: React.MouseEvent, url: string) => {
      if (e.ctrlKey || e.metaKey) {
        e.preventDefault();
        handleOpenBackground(url);
        return;
      }
      if (activeTabId) {
        fireAndForgetIpc(api.tabs.navigate(activeTabId, url), {
          label: 'BookmarksBar.navigate',
        });
      } else {
        fireAndForgetIpc(api.tabs.create({ url, activate: true }), {
          label: 'BookmarksBar.openTab',
        });
      }
    },
    [activeTabId, api, handleOpenBackground]
  );

  const openEditModal = (bm: Bookmark) => {
    setEditingBm(bm);
    setEditTitle(bm.title);
    setEditUrl(bm.url);
    setEditFolder(bm.folder || BOOKMARKS_BAR_FOLDER_ID);
    setEditUrlError('');
    setCtxMenu(null);
  };

  const handleSaveEdit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!editingBm) return;
    const validUrl = validateBookmarkUrl(editUrl);
    if (!validUrl) {
      setEditUrlError(t('bookmarks.invalidUrl'));
      showToast(t('bookmarks.invalidUrl'), 'error');
      return;
    }
    setEditUrlError('');
    try {
      await api.bookmarks.update(editingBm.id, {
        title: editTitle.trim() || validUrl,
        url: validUrl,
        folder: editFolder.trim() || BOOKMARKS_BAR_FOLDER_ID,
      });
      await refreshBookmarks();
      showToast(t('bookmarks.savedToast'), 'success');
      setEditingBm(null);
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleCtxMenuKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      setCtxMenu(null);
      return;
    }
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp' && e.key !== 'Home' && e.key !== 'End') {
      return;
    }
    const container = ctxMenuRef.current;
    if (!container) return;
    const items = Array.from(
      container.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not(:disabled)')
    );
    if (items.length === 0) return;
    e.preventDefault();
    const target = e.target as HTMLElement | null;
    const currentIdx = target ? items.indexOf(target as HTMLButtonElement) : -1;
    let nextIdx = 0;
    if (e.key === 'ArrowDown') {
      nextIdx = currentIdx === -1 ? 0 : (currentIdx + 1) % items.length;
    } else if (e.key === 'ArrowUp') {
      nextIdx = currentIdx <= 0 ? items.length - 1 : currentIdx - 1;
    } else if (e.key === 'Home') {
      nextIdx = 0;
    } else if (e.key === 'End') {
      nextIdx = items.length - 1;
    }
    items[nextIdx]?.focus();
  };

  return (
    <div
      ref={barRef}
      className="aether-bookmarks-bar relative flex items-center h-[var(--aether-bookmarks-bar-h,32px)] px-2.5 gap-1 bg-tonal-surface-low border-b border-chrome overflow-hidden shrink-0"
    >
      {(allBarBookmarks.length > 0 || folderNames.length > 0) && (
        <div
          ref={measureRef}
          aria-hidden="true"
          className="pointer-events-none invisible absolute start-0 top-0 flex items-center gap-1 whitespace-nowrap"
        >
          {allBarBookmarks.map((bm) => (
            <span
              key={`m-${bm.id}`}
              data-measure-kind="bookmark"
              className="inline-flex items-center gap-1.5 h-6 px-2 rounded-ae-md text-caption shrink-0 max-w-[160px]"
            >
              <span className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{bm.title}</span>
            </span>
          ))}
          {folderNames.map((folderName) => (
            <span
              key={`m-folder-${folderName}`}
              data-measure-kind="folder"
              className="inline-flex items-center gap-1 h-6 px-2 rounded-ae-md text-caption shrink-0 max-w-[140px]"
            >
              <span className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{folderName}</span>
              <span className="w-3 h-3 shrink-0" />
            </span>
          ))}
        </div>
      )}

      {allBarBookmarks.length === 0 && folderNames.length === 0 ? (
        <span className="text-caption text-chrome-muted px-1">{t('bookmarks.barEmpty')}</span>
      ) : (
        <>
          {barBookmarks.map((bm) => (
            <button
              key={bm.id}
              type="button"
              onClick={(e) => handleBookmarkClick(e, bm.url)}
              onMouseDown={(e) => {
                if (e.button === 1) e.preventDefault();
              }}
              onAuxClick={(e) => {
                if (e.button === 1) {
                  e.preventDefault();
                  handleOpenBackground(bm.url);
                }
              }}
              onContextMenu={(e) => {
                e.preventDefault();
                setCtxMenu({ bm, x: e.clientX, y: e.clientY });
              }}
              title={`${bm.title}\n${bm.url}\n${t('bookmarks.middleClickHint')}`}
              className="flex items-center gap-1.5 h-6 px-2 rounded-ae-lg text-caption text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high shrink-0 max-w-[160px] transition-colors"
            >
              <BookmarkFavicon src={bm.favicon} url={bm.url} title={bm.title} />
              <span className="truncate">{bm.title}</span>
            </button>
          ))}

          {barFolders.map((folderName) => {
            const isOpen = openFolder === folderName;
            return (
              <button
                key={`folder-${folderName}`}
                ref={(el) => {
                  folderBtnRefs.current[folderName] = el;
                }}
                type="button"
                aria-expanded={isOpen}
                onClick={(e) => {
                  openFolderRef.current = e.currentTarget;
                  setOpenFolder((prev) => (prev === folderName ? null : folderName));
                }}
                className={`flex items-center gap-1 h-6 px-2 rounded-ae-lg text-caption shrink-0 max-w-[140px] transition-colors ${
                  isOpen
                    ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
                    : 'text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high'
                }`}
              >
                <Folder
                  className={`w-3.5 h-3.5 shrink-0 ${
                    isOpen
                      ? 'text-tonal-on-teal-soft'
                      : 'text-tonal-teal'
                  }`}
                  strokeWidth={1.75}
                />
                <span className="truncate">{folderName}</span>
                <ChevronDown className="w-3 h-3 opacity-70 shrink-0" strokeWidth={1.75} />
              </button>
            );
          })}
        </>
      )}

      {totalOverflowCount > 0 && (
        <Button
          ref={overflowBtnRef}
          variant="ghost"
          size="xs"
          active={overflowOpen}
          aria-label={`${t('bookmarks.more')} (${totalOverflowCount})`}
          title={`${t('bookmarks.more')} (${totalOverflowCount})`}
          aria-expanded={overflowOpen}
          onClick={() => setOverflowOpen((v) => !v)}
          className={`gap-0.5 px-1.5 rounded-ae-lg text-caption shrink-0 ${
            overflowOpen
              ? 'bg-tonal-teal-soft text-tonal-on-teal-soft hover:bg-tonal-teal-soft'
              : 'text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high'
          }`}
        >
          <ChromeIcon icon={ChevronsRight} className="w-3.5 h-3.5 rtl:rotate-180" />
          <span className="font-mono tabular-nums font-medium">{totalOverflowCount}</span>
        </Button>
      )}

      <div ref={allBookmarksRef} className="ms-auto shrink-0">
        <Button
          variant="ghost"
          size="xs"
          aria-label={t('bookmarks.allBookmarks')}
          title={t('bookmarks.allBookmarks')}
          onClick={() => openInternalPage('bookmarks')}
          className="gap-1 px-2 rounded-ae-lg text-caption text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high"
        >
          <ChromeIcon icon={FolderOpen} className="w-3 h-3 shrink-0" />
          <span className="hidden sm:inline">{t('bookmarks.allBookmarks')}</span>
        </Button>
      </div>

      <AnchoredPopover
        isOpen={openFolder !== null}
        onClose={() => setOpenFolder(null)}
        anchorRef={openFolderRef}
        align="start"
        size="sm"
        ariaLabel={openFolder ?? t('bookmarks.folder')}
      >
        <div className="p-1.5 space-y-0.5 text-caption text-chrome">
          <div className="px-2.5 py-1 text-caption font-semibold text-chrome-secondary">
            {openFolder} ({folderBookmarks.length})
          </div>
          {folderBookmarks.length === 0 ? (
            <div className="px-3 py-2 text-chrome-muted text-caption">{t('bookmarks.empty')}</div>
          ) : (
            folderBookmarks.map((bm) => (
              <button
                key={bm.id}
                type="button"
                onClick={(e) => {
                  handleBookmarkClick(e, bm.url);
                  setOpenFolder(null);
                }}
                onMouseDown={(e) => {
                  if (e.button === 1) e.preventDefault();
                }}
                onAuxClick={(e) => {
                  if (e.button === 1) {
                    e.preventDefault();
                    handleOpenBackground(bm.url);
                    setOpenFolder(null);
                  }
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  setOpenFolder(null);
                  setCtxMenu({ bm, x: e.clientX, y: e.clientY });
                }}
                title={`${bm.title}\n${bm.url}\n${t('bookmarks.middleClickHint')}`}
                className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-ae-lg hover:bg-tonal-surface-high text-start transition-colors"
              >
                <BookmarkFavicon src={bm.favicon} url={bm.url} title={bm.title} />
                <span className="truncate">{bm.title}</span>
              </button>
            ))
          )}
        </div>
      </AnchoredPopover>

      <AnchoredPopover
        isOpen={overflowOpen && totalOverflowCount > 0}
        onClose={() => setOverflowOpen(false)}
        anchorRef={overflowBtnRef}
        align="end"
        size="sm"
        ariaLabel={t('bookmarks.more')}
      >
        <div className="p-1.5 space-y-0.5 text-caption text-chrome">
          <div className="px-2.5 py-1 text-caption font-semibold text-chrome-secondary">
            {t('bookmarks.more')} ({totalOverflowCount})
          </div>
          {overflowBookmarks.map((bm) => (
            <button
              key={bm.id}
              type="button"
              onClick={(e) => {
                handleBookmarkClick(e, bm.url);
                setOverflowOpen(false);
              }}
              onMouseDown={(e) => {
                if (e.button === 1) e.preventDefault();
              }}
              onAuxClick={(e) => {
                if (e.button === 1) {
                  e.preventDefault();
                  handleOpenBackground(bm.url);
                  setOverflowOpen(false);
                }
              }}
              onContextMenu={(e) => {
                e.preventDefault();
                setOverflowOpen(false);
                setCtxMenu({ bm, x: e.clientX, y: e.clientY });
              }}
              title={`${bm.title}\n${bm.url}\n${t('bookmarks.middleClickHint')}`}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-ae-lg hover:bg-tonal-surface-high text-start transition-colors"
            >
              <BookmarkFavicon src={bm.favicon} url={bm.url} title={bm.title} />
              <span className="truncate">{bm.title}</span>
            </button>
          ))}
          {overflowFolders.length > 0 && overflowBookmarks.length > 0 && (
            <div className="my-1 h-px mx-1.5 bg-tonal-surface-high" />
          )}
          {overflowFolders.map((folderName) => (
            <button
              key={`overflow-folder-${folderName}`}
              type="button"
              onClick={() => {
                openFolderRef.current = overflowBtnRef.current;
                setOverflowOpen(false);
                setOpenFolder(folderName);
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-ae-lg hover:bg-tonal-surface-high text-start transition-colors"
            >
              <Folder className="w-3.5 h-3.5 text-tonal-teal shrink-0" strokeWidth={1.75} />
              <span className="truncate flex-1">{folderName}</span>
              <ChevronDown className="w-3 h-3 text-chrome-muted shrink-0" strokeWidth={1.75} />
            </button>
          ))}
        </div>
      </AnchoredPopover>

      <BookmarksBarContextMenu
        ctxMenu={ctxMenu}
        clampedCtxPos={clampedCtxPos}
        ctxMenuRef={ctxMenuRef}
        onClose={() => setCtxMenu(null)}
        onKeyDown={handleCtxMenuKeyDown}
        onOpenNewTab={(url) => {
          fireAndForgetIpc(api.tabs.create({ url, activate: true }), {
            label: 'BookmarksBar.ctxOpenNewTab',
          });
          setCtxMenu(null);
        }}
        onEdit={openEditModal}
        onCopyUrl={(url) => {
          if (ctxActionBusyRef.current) return;
          setCtxMenu(null);
          ctxActionBusyRef.current = true;
          void navigator.clipboard
            .writeText(url)
            .then(() => showToast(t('bookmarks.copyUrl'), 'info'))
            .catch(() => showToast(t('common.actionFailed'), 'error'))
            .finally(() => {
              ctxActionBusyRef.current = false;
            });
        }}
        onDelete={(bmId) => {
          if (ctxActionBusyRef.current) return;
          setCtxMenu(null);
          ctxActionBusyRef.current = true;
          void api.bookmarks
            .remove(bmId)
            .then(() => refreshBookmarks())
            .then(() => showToast(t('bookmarks.deleteBookmark'), 'info'))
            .catch(() => showToast(t('common.actionFailed'), 'error'))
            .finally(() => {
              ctxActionBusyRef.current = false;
            });
        }}
        t={t}
      />

      <BookmarksBarEditModal
        editingBm={editingBm}
        editTitle={editTitle}
        editUrl={editUrl}
        editFolder={editFolder}
        editUrlError={editUrlError}
        onChangeTitle={setEditTitle}
        onChangeUrl={(val) => {
          setEditUrl(val);
          if (editUrlError) setEditUrlError('');
        }}
        onChangeFolder={setEditFolder}
        onSubmit={(e) => void handleSaveEdit(e)}
        onClose={() => {
          setEditingBm(null);
          setEditUrlError('');
        }}
        t={t}
      />
    </div>
  );
});

BookmarksBar.displayName = 'BookmarksBar';
