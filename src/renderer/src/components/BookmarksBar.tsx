import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  Bookmark as BookmarkIcon,
  ChevronDown,
  ChevronsRight,
  Copy,
  ExternalLink,
  Folder,
  FolderOpen,
  Pencil,
  Trash2,
} from 'lucide-react';
import { BOOKMARKS_BAR_FOLDER_ID } from '@shared/constants';
import type { Bookmark } from '@shared/types';
import { useApi, useBookmarks, useOverlayCore, useTabsCore, useToast } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { AnchoredPopover } from './AnchoredPopover';
import { FloatingLayerPortal } from './FloatingLayerPortal';
import { ModalShell } from './ModalShell';
import { SiteFavicon } from './chrome/SiteFavicon';

export function validateBookmarkUrl(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed || /[\r\n\0]/.test(trimmed)) return null;
  if (/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(trimmed)) {
    try {
      const parsed = new URL(trimmed);
      if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
        return parsed.hostname ? parsed.toString() : null;
      }
      if (parsed.protocol === 'aether:') {
        return parsed.toString();
      }
      return null;
    } catch {
      return null;
    }
  }
  if (/\s/.test(trimmed)) return null;
  try {
    const candidate = new URL(`https://${trimmed}`);
    if (!candidate.hostname || (!candidate.hostname.includes('.') && candidate.hostname !== 'localhost')) {
      return null;
    }
    return candidate.toString();
  } catch {
    return null;
  }
}

const BookmarkFavicon: React.FC<{ src?: string; className?: string }> = ({
  src,
  className = 'w-3.5 h-3.5 rounded-sm shrink-0',
}) => (
  <SiteFavicon
    src={src}
    className={`${className} object-contain`}
    fallback={<BookmarkIcon className="w-3 h-3 text-accent shrink-0" />}
  />
);

export const BookmarksBar: React.FC = React.memo(() => {
  const api = useApi();
  const { activeTabId, openInternalPage } = useTabsCore();
  const { bookmarks, refreshBookmarks } = useBookmarks();
  const { registerDismissHandler } = useOverlayCore();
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
    () =>
      openFolder
        ? bookmarks.filter((b) => (b.folder || '').trim() === openFolder)
        : [],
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
    const horizontalChrome = 28; // px-2.5 + gap buffers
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
      void api.tabs.create({ url, activate: false });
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
        void api.tabs.navigate(activeTabId, url);
      } else {
        void api.tabs.create({ url, activate: true });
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

  const renderContextMenu = () => {
    if (!ctxMenu) return null;
    const menuLeft =
      clampedCtxPos?.left ?? Math.max(8, Math.min(ctxMenu.x, window.innerWidth - 200));
    const menuTop =
      clampedCtxPos?.top ?? Math.max(8, Math.min(ctxMenu.y, window.innerHeight - 170));
    return (
      <FloatingLayerPortal>
        <div
          className="fixed inset-0 z-50"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) setCtxMenu(null);
          }}
          onContextMenu={(e) => {
            e.preventDefault();
            setCtxMenu(null);
          }}
        >
          <div
            ref={ctxMenuRef}
            tabIndex={-1}
            role="menu"
            aria-label={ctxMenu.bm.title || t('bookmarks.title')}
            data-aether-cutout="true"
            data-cutout-interactive="true"
            className="surface-popover fixed w-48 max-w-[calc(100vw-16px)] rounded-2xl bg-[var(--aether-tonal-surface-low)] p-1.5 space-y-0.5 text-[12px] text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
            style={{
              left: menuLeft,
              top: menuTop,
            }}
            onClick={(e) => e.stopPropagation()}
            onKeyDown={handleCtxMenuKeyDown}
          >
            <button
              type="button"
              role="menuitem"
              tabIndex={-1}
              onClick={() => {
                void api.tabs.create({ url: ctxMenu.bm.url, activate: true });
                setCtxMenu(null);
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg hover:bg-[var(--aether-tonal-surface-high)] focus-visible:bg-[var(--aether-tonal-surface-high)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent text-left transition-colors"
            >
              <ExternalLink className="w-3.5 h-3.5 text-chrome-muted" />
              {t('bookmarks.openNewTab')}
            </button>
            <button
              type="button"
              role="menuitem"
              tabIndex={-1}
              onClick={() => openEditModal(ctxMenu.bm)}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg hover:bg-[var(--aether-tonal-surface-high)] focus-visible:bg-[var(--aether-tonal-surface-high)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent text-left transition-colors"
            >
              <Pencil className="w-3.5 h-3.5 text-chrome-muted" />
              {t('common.edit')}
            </button>
            <button
              type="button"
              role="menuitem"
              tabIndex={-1}
              onClick={async () => {
                if (ctxActionBusyRef.current) return;
                const url = ctxMenu.bm.url;
                setCtxMenu(null);
                ctxActionBusyRef.current = true;
                try {
                  await navigator.clipboard.writeText(url);
                  showToast(t('bookmarks.copyUrl'), 'info');
                } catch {
                  showToast(t('common.actionFailed'), 'error');
                } finally {
                  ctxActionBusyRef.current = false;
                }
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg hover:bg-[var(--aether-tonal-surface-high)] focus-visible:bg-[var(--aether-tonal-surface-high)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent text-left transition-colors"
            >
              <Copy className="w-3.5 h-3.5 text-chrome-muted" />
              {t('bookmarks.copyUrl')}
            </button>
            <div className="my-1 h-px mx-1.5 bg-[var(--aether-tonal-surface-high)]" />
            <button
              type="button"
              role="menuitem"
              tabIndex={-1}
              onClick={async () => {
                if (ctxActionBusyRef.current) return;
                const bmId = ctxMenu.bm.id;
                setCtxMenu(null);
                ctxActionBusyRef.current = true;
                try {
                  await api.bookmarks.remove(bmId);
                  await refreshBookmarks();
                  showToast(t('bookmarks.deleteBookmark'), 'info');
                } catch {
                  showToast(t('common.actionFailed'), 'error');
                } finally {
                  ctxActionBusyRef.current = false;
                }
              }}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg hover:bg-[var(--aether-danger-bg)] focus-visible:bg-[var(--aether-danger-bg)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent text-[var(--aether-danger-fg)] text-left transition-colors"
            >
              <Trash2 className="w-3.5 h-3.5" />
              {t('bookmarks.deleteBookmark')}
            </button>
          </div>
        </div>
      </FloatingLayerPortal>
    );
  };

  return (
    <div
      ref={barRef}
      className="relative flex items-center h-8 px-2.5 gap-1 bg-[var(--aether-tonal-surface-low)] border-b border-[var(--aether-tonal-surface-high)] overflow-hidden shrink-0"
    >
      {/* Hidden measurement strip so dynamic ResizeObserver overflow never flickers */}
      {(allBarBookmarks.length > 0 || folderNames.length > 0) && (
        <div
          ref={measureRef}
          aria-hidden="true"
          className="pointer-events-none invisible absolute left-0 top-0 flex items-center gap-1 whitespace-nowrap"
        >
          {allBarBookmarks.map((bm) => (
            <span
              key={`m-${bm.id}`}
              data-measure-kind="bookmark"
              className="inline-flex items-center gap-1.5 h-6 px-2 rounded-md text-[12px] shrink-0 max-w-[160px]"
            >
              <span className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{bm.title}</span>
            </span>
          ))}
          {folderNames.map((folderName) => (
            <span
              key={`m-folder-${folderName}`}
              data-measure-kind="folder"
              className="inline-flex items-center gap-1 h-6 px-2 rounded-md text-[12px] shrink-0 max-w-[140px]"
            >
              <span className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{folderName}</span>
              <span className="w-3 h-3 shrink-0" />
            </span>
          ))}
        </div>
      )}

      {allBarBookmarks.length === 0 && folderNames.length === 0 ? (
        <span className="text-[11px] text-chrome-muted px-1">
          {t('bookmarks.barEmpty')}
        </span>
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
              className="flex items-center gap-1.5 h-6 px-2 rounded-lg text-[12px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] shrink-0 max-w-[160px] transition-colors"
            >
              <BookmarkFavicon src={bm.favicon} />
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
                className={`flex items-center gap-1 h-6 px-2 rounded-lg text-[12px] shrink-0 max-w-[140px] transition-colors ${
                  isOpen
                    ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                    : 'text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)]'
                }`}
              >
                <Folder className={`w-3.5 h-3.5 shrink-0 ${isOpen ? 'text-[var(--aether-tonal-on-teal-soft)]' : 'text-[var(--aether-tonal-teal)]'}`} />
                <span className="truncate">{folderName}</span>
                <ChevronDown className="w-3 h-3 opacity-70 shrink-0" />
              </button>
            );
          })}
        </>
      )}

      {totalOverflowCount > 0 && (
        <button
          ref={overflowBtnRef}
          type="button"
          aria-label={t('bookmarks.more')}
          title={`${t('bookmarks.more')} (${totalOverflowCount})`}
          aria-expanded={overflowOpen}
          onClick={() => setOverflowOpen((v) => !v)}
          className={`flex items-center gap-0.5 h-6 px-1.5 rounded-lg text-[11px] shrink-0 transition-colors ${
            overflowOpen
              ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
              : 'text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)]'
          }`}
        >
          <ChevronsRight className="w-3.5 h-3.5" />
          <span className="font-mono tabular-nums font-medium">{totalOverflowCount}</span>
        </button>
      )}

      <div ref={allBookmarksRef} className="ml-auto shrink-0">
        <button
          type="button"
          aria-label={t('bookmarks.allBookmarks')}
          title={t('bookmarks.allBookmarks')}
          onClick={() => openInternalPage('bookmarks')}
          className="flex items-center gap-1 h-6 px-2 rounded-lg text-[11px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] transition-colors"
        >
          <FolderOpen className="w-3 h-3 shrink-0" />
          <span className="hidden sm:inline">{t('bookmarks.allBookmarks')}</span>
        </button>
      </div>

      {/* Folder Dropdown Popover */}
      <AnchoredPopover
        isOpen={openFolder !== null}
        onClose={() => setOpenFolder(null)}
        anchorRef={openFolderRef}
        align="start"
        widthClassName="w-64 max-w-[calc(100vw-16px)]"
        ariaLabel={openFolder ?? t('bookmarks.folder')}
      >
        <div className="p-1.5 space-y-0.5 text-[12px] text-chrome">
          <div className="px-2.5 py-1 font-mono text-[10px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
            {openFolder} ({folderBookmarks.length})
          </div>
          {folderBookmarks.length === 0 ? (
            <div className="px-3 py-2 text-chrome-muted text-[11px]">{t('bookmarks.empty')}</div>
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
                className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg hover:bg-[var(--aether-tonal-surface-high)] text-left transition-colors"
              >
                <BookmarkFavicon src={bm.favicon} />
                <span className="truncate">{bm.title}</span>
              </button>
            ))
          )}
        </div>
      </AnchoredPopover>

      {/* Overflow Bookmarks & Folders Popover (>>) */}
      <AnchoredPopover
        isOpen={overflowOpen && totalOverflowCount > 0}
        onClose={() => setOverflowOpen(false)}
        anchorRef={overflowBtnRef}
        align="end"
        widthClassName="w-64 max-w-[calc(100vw-16px)]"
        ariaLabel={t('bookmarks.more')}
      >
        <div className="p-1.5 space-y-0.5 text-[12px] text-chrome">
          <div className="px-2.5 py-1 font-mono text-[10px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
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
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg hover:bg-[var(--aether-tonal-surface-high)] text-left transition-colors"
            >
              <BookmarkFavicon src={bm.favicon} />
              <span className="truncate">{bm.title}</span>
            </button>
          ))}
          {overflowFolders.length > 0 && overflowBookmarks.length > 0 && (
            <div className="my-1 h-px mx-1.5 bg-[var(--aether-tonal-surface-high)]" />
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
              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg hover:bg-[var(--aether-tonal-surface-high)] text-left transition-colors"
            >
              <Folder className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
              <span className="truncate flex-1">{folderName}</span>
              <ChevronDown className="w-3 h-3 text-chrome-muted shrink-0" />
            </button>
          ))}
        </div>
      </AnchoredPopover>

      {renderContextMenu()}

      <ModalShell
        isOpen={editingBm !== null}
        onClose={() => {
          setEditingBm(null);
          setEditUrlError('');
        }}
        ariaLabel={t('bookmarks.editBookmark')}
        title={t('bookmarks.editBookmark')}
        icon={<Pencil className="w-4 h-4 text-accent" />}
        closeLabel={t('common.close')}
        scrim
      >
        <form onSubmit={(e) => void handleSaveEdit(e)} className="p-4 space-y-3 text-[12px]">
          <label className="block space-y-1">
            <span className="text-[11px] text-chrome-muted">{t('bookmarks.titlePlaceholder')}</span>
            <input
              autoFocus
              value={editTitle}
              onChange={(e) => setEditTitle(e.target.value)}
              className="w-full px-3 py-1.5 rounded-xl bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-chrome focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)]"
            />
          </label>
          <label className="block space-y-1">
            <span className="text-[11px] text-chrome-muted">URL</span>
            <input
              value={editUrl}
              onChange={(e) => {
                setEditUrl(e.target.value);
                if (editUrlError) setEditUrlError('');
              }}
              className={`w-full px-3 py-1.5 rounded-xl bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-chrome font-mono focus:outline-none focus-visible:ring-2 ${
                editUrlError
                  ? 'ring-1 ring-[var(--aether-danger-border)] focus-visible:ring-[var(--aether-danger-fg)]'
                  : 'focus-visible:ring-[var(--aether-tonal-indigo)]'
              }`}
            />
            {editUrlError && (
              <span className="block text-[11px] text-[var(--aether-danger-fg)]">{editUrlError}</span>
            )}
          </label>
          <label className="block space-y-1">
            <span className="text-[11px] text-chrome-muted">{t('bookmarks.folderPlaceholder')}</span>
            <input
              value={editFolder}
              onChange={(e) => setEditFolder(e.target.value)}
              className="w-full px-3 py-1.5 rounded-xl bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-chrome focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)]"
            />
          </label>
          <div className="flex items-center justify-end gap-2 pt-1">
            <button
              type="button"
              onClick={() => {
                setEditingBm(null);
                setEditUrlError('');
              }}
              className="px-3 py-1.5 rounded-xl bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-chrome font-medium transition-colors"
            >
              {t('common.cancel')}
            </button>
            <button
              type="submit"
              className="px-3.5 py-1.5 rounded-xl bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold hover:opacity-95 transition-opacity"
            >
              {t('common.save')}
            </button>
          </div>
        </form>
      </ModalShell>
    </div>
  );
});

BookmarksBar.displayName = 'BookmarksBar';
