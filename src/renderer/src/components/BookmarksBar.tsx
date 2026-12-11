import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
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
import type { Bookmark } from '@shared/types';
import { useBookmarks, useOverlay, useSettings, useTabsCore, useToast } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { isSafeChromeImageSrc } from '../utils/format';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { AnchoredPopover } from './AnchoredPopover';
import { ModalShell } from './ModalShell';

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
}) => {
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    setFailed(false);
  }, [src]);

  if (isSafeChromeImageSrc(src) && !failed) {
    return (
      <img
        src={src}
        alt=""
        className={`${className} object-contain`}
        onError={() => setFailed(true)}
      />
    );
  }
  return <BookmarkIcon className="w-3 h-3 text-accent shrink-0" />;
};

export const BookmarksBar: React.FC = React.memo(() => {
  const { api } = useSettings();
  const { activeTabId, openInternalPage } = useTabsCore();
  const { bookmarks, refreshBookmarks } = useBookmarks();
  const { registerDismissHandler } = useOverlay();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [ctxMenu, setCtxMenu] = useState<{ bm: Bookmark; x: number; y: number } | null>(null);
  const [overflowOpen, setOverflowOpen] = useState(false);
  const [openFolder, setOpenFolder] = useState<{ name: string; rect: DOMRect } | null>(null);
  const [editingBm, setEditingBm] = useState<Bookmark | null>(null);
  const [editTitle, setEditTitle] = useState('');
  const [editUrl, setEditUrl] = useState('');
  const [editFolder, setEditFolder] = useState('Bookmarks Bar');
  const [editUrlError, setEditUrlError] = useState('');

  const barRef = useRef<HTMLDivElement>(null);
  const measureRef = useRef<HTMLDivElement>(null);
  const allBookmarksRef = useRef<HTMLDivElement>(null);
  const overflowBtnRef = useRef<HTMLButtonElement>(null);
  const ctxMenuRef = useRef<HTMLDivElement>(null);

  useFocusTrap(Boolean(ctxMenu), ctxMenuRef, {
    onEscape: () => setCtxMenu(null),
  });

  useEffect(() => {
    if (!registerDismissHandler) return;
    return registerDismissHandler(() => {
      setOverflowOpen(false);
      setOpenFolder(null);
      setCtxMenu(null);
    });
  }, [registerDismissHandler]);

  const allBarBookmarks = useMemo(
    () => bookmarks.filter((b) => b.folder === 'Bookmarks Bar' || !b.folder),
    [bookmarks]
  );

  const folderNames = useMemo(() => {
    const names = new Set<string>();
    for (const b of bookmarks) {
      const f = (b.folder || '').trim();
      if (f && f !== 'Bookmarks Bar') {
        names.add(f);
      }
    }
    return Array.from(names);
  }, [bookmarks]);

  const folderBookmarks = useMemo(
    () =>
      openFolder
        ? bookmarks.filter((b) => (b.folder || '').trim() === openFolder.name)
        : [],
    [bookmarks, openFolder]
  );

  const [visibleCount, setVisibleCount] = useState<number>(allBarBookmarks.length);

  const recomputeVisibleCount = useCallback(() => {
    const barEl = barRef.current;
    const measureEl = measureRef.current;
    if (!barEl || !measureEl) {
      setVisibleCount(allBarBookmarks.length);
      return;
    }
    const barWidth = barEl.clientWidth;
    if (barWidth <= 0) return;

    const rightWidth = allBookmarksRef.current?.offsetWidth ?? 110;
    const foldersReserve = folderNames.length * 120;
    const horizontalChrome = 28; // px-2.5 + gap buffers
    const moreBtnReserve = 52;
    const availWithoutMore = Math.max(0, barWidth - horizontalChrome - rightWidth - foldersReserve);
    const availWithMore = Math.max(0, availWithoutMore - moreBtnReserve);

    const children = Array.from(measureEl.children) as HTMLElement[];
    const gap = 4;
    let totalAll = 0;
    for (let i = 0; i < children.length; i++) {
      totalAll += (i > 0 ? gap : 0) + (children[i]?.offsetWidth || 100);
    }

    if (totalAll <= availWithoutMore) {
      setVisibleCount(allBarBookmarks.length);
      return;
    }

    let used = 0;
    let count = 0;
    for (let i = 0; i < children.length; i++) {
      const w = children[i]?.offsetWidth || 100;
      const nextUsed = used + (i > 0 ? gap : 0) + w;
      if (nextUsed > availWithMore) break;
      used = nextUsed;
      count++;
    }
    setVisibleCount(count);
  }, [allBarBookmarks.length, folderNames.length]);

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

  const clampedVisibleCount = Math.min(visibleCount, allBarBookmarks.length);
  const barBookmarks = allBarBookmarks.slice(0, clampedVisibleCount);
  const overflowBookmarks = allBarBookmarks.slice(clampedVisibleCount);

  useEffect(() => {
    if (overflowBookmarks.length === 0 && overflowOpen) {
      setOverflowOpen(false);
    }
  }, [overflowBookmarks.length, overflowOpen]);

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
    setEditFolder(bm.folder || 'Bookmarks Bar');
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
        folder: editFolder.trim() || 'Bookmarks Bar',
      });
      await refreshBookmarks();
      showToast(t('bookmarks.savedToast'), 'success');
      setEditingBm(null);
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const renderContextMenu = () => {
    if (!ctxMenu) return null;
    const menuNode = (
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
          role="menu"
          data-aether-cutout="true"
          data-cutout-interactive="true"
          className="surface-popover fixed w-48 max-w-[calc(100vw-16px)] rounded-xl bg-chrome-surface border border-chrome py-1.5 text-[12px] text-chrome"
          style={{
            left: Math.max(8, Math.min(ctxMenu.x, window.innerWidth - 200)),
            top: Math.max(8, Math.min(ctxMenu.y, window.innerHeight - 170)),
          }}
          onClick={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            onClick={() => {
              void api.tabs.create({ url: ctxMenu.bm.url, activate: true });
              setCtxMenu(null);
            }}
            className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-chrome-hover text-left"
          >
            <ExternalLink className="w-3.5 h-3.5 text-chrome-muted" />
            {t('bookmarks.openNewTab')}
          </button>
          <button
            type="button"
            onClick={() => openEditModal(ctxMenu.bm)}
            className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-chrome-hover text-left"
          >
            <Pencil className="w-3.5 h-3.5 text-chrome-muted" />
            {t('common.edit')}
          </button>
          <button
            type="button"
            onClick={async () => {
              try {
                await navigator.clipboard.writeText(ctxMenu.bm.url);
                showToast(t('bookmarks.copyUrl'), 'info');
              } catch {
                showToast(t('common.actionFailed'), 'error');
              }
              setCtxMenu(null);
            }}
            className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-chrome-hover text-left"
          >
            <Copy className="w-3.5 h-3.5 text-chrome-muted" />
            {t('bookmarks.copyUrl')}
          </button>
          <div className="my-1 border-t border-chrome" />
          <button
            type="button"
            onClick={async () => {
              try {
                await api.bookmarks.remove(ctxMenu.bm.id);
                await refreshBookmarks();
                showToast(t('bookmarks.deleteBookmark'), 'info');
              } catch {
                showToast(t('common.actionFailed'), 'error');
              }
              setCtxMenu(null);
            }}
            className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-left"
          >
            <Trash2 className="w-3.5 h-3.5" />
            {t('bookmarks.deleteBookmark')}
          </button>
        </div>
      </div>
    );
    if (typeof document !== 'undefined') {
      const host = document.getElementById('aether-floating-layer');
      if (host) return createPortal(menuNode, host);
    }
    return menuNode;
  };

  return (
    <div
      ref={barRef}
      className="relative flex items-center h-8 px-2.5 gap-1 bg-chrome-surface border-t border-chrome overflow-hidden shrink-0"
    >
      {/* Hidden measurement strip so dynamic ResizeObserver overflow never flickers */}
      {allBarBookmarks.length > 0 && (
        <div
          ref={measureRef}
          aria-hidden="true"
          className="pointer-events-none invisible absolute left-0 top-0 flex items-center gap-1 whitespace-nowrap"
        >
          {allBarBookmarks.map((bm) => (
            <span
              key={`m-${bm.id}`}
              className="inline-flex items-center gap-1.5 h-6 px-2 rounded-md text-[12px] shrink-0 max-w-[160px]"
            >
              <span className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{bm.title}</span>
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
              className="flex items-center gap-1.5 h-6 px-2 rounded-md text-[12px] text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0 max-w-[160px]"
            >
              <BookmarkFavicon src={bm.favicon} />
              <span className="truncate">{bm.title}</span>
            </button>
          ))}

          {folderNames.map((folderName) => {
            const isOpen = openFolder?.name === folderName;
            return (
              <button
                key={`folder-${folderName}`}
                type="button"
                aria-expanded={isOpen}
                onClick={(e) => {
                  const rect = e.currentTarget.getBoundingClientRect();
                  setOpenFolder((prev) =>
                    prev?.name === folderName ? null : { name: folderName, rect }
                  );
                }}
                className={`flex items-center gap-1 h-6 px-2 rounded-md text-[12px] shrink-0 max-w-[140px] transition-colors ${
                  isOpen
                    ? 'bg-accent-soft text-accent'
                    : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
                }`}
              >
                <Folder className="w-3.5 h-3.5 text-accent shrink-0" />
                <span className="truncate">{folderName}</span>
                <ChevronDown className="w-3 h-3 opacity-70 shrink-0" />
              </button>
            );
          })}
        </>
      )}

      {overflowBookmarks.length > 0 && (
        <button
          ref={overflowBtnRef}
          type="button"
          aria-label={t('bookmarks.more')}
          title={`${t('bookmarks.more')} (${overflowBookmarks.length})`}
          aria-expanded={overflowOpen}
          onClick={() => setOverflowOpen((v) => !v)}
          className={`flex items-center gap-0.5 h-6 px-1.5 rounded-md text-[11px] shrink-0 transition-colors ${
            overflowOpen
              ? 'bg-accent-soft text-accent'
              : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
          }`}
        >
          <ChevronsRight className="w-3.5 h-3.5" />
          <span className="tabular-nums font-medium">{overflowBookmarks.length}</span>
        </button>
      )}

      <div ref={allBookmarksRef} className="ml-auto shrink-0">
        <button
          type="button"
          aria-label={t('bookmarks.allBookmarks')}
          title={t('bookmarks.allBookmarks')}
          onClick={() => openInternalPage('bookmarks')}
          className="flex items-center gap-1 h-6 px-2 rounded-md text-[11px] text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
        >
          <FolderOpen className="w-3 h-3 shrink-0" />
          <span className="hidden sm:inline">{t('bookmarks.allBookmarks')}</span>
        </button>
      </div>

      {/* Folder Dropdown Popover */}
      <AnchoredPopover
        isOpen={openFolder !== null}
        onClose={() => setOpenFolder(null)}
        anchorRect={openFolder?.rect ?? null}
        align="start"
        widthClassName="w-64 max-w-[calc(100vw-16px)]"
        ariaLabel={openFolder?.name ?? t('bookmarks.folder')}
      >
        <div className="py-1.5 text-[12px] text-chrome">
          <div className="px-3 py-1 text-[10px] font-semibold uppercase tracking-wider text-chrome-muted">
            {openFolder?.name} ({folderBookmarks.length})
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
                className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-chrome-hover text-left"
              >
                <BookmarkFavicon src={bm.favicon} />
                <span className="truncate">{bm.title}</span>
              </button>
            ))
          )}
        </div>
      </AnchoredPopover>

      {/* Overflow Bookmarks Popover (>>) */}
      <AnchoredPopover
        isOpen={overflowOpen && overflowBookmarks.length > 0}
        onClose={() => setOverflowOpen(false)}
        anchorRef={overflowBtnRef}
        align="end"
        widthClassName="w-64 max-w-[calc(100vw-16px)]"
        ariaLabel={t('bookmarks.more')}
      >
        <div className="py-1.5 text-[12px] text-chrome">
          <div className="px-3 py-1 text-[10px] font-semibold uppercase tracking-wider text-chrome-muted">
            {t('bookmarks.more')} ({overflowBookmarks.length})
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
              className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-chrome-hover text-left"
            >
              <BookmarkFavicon src={bm.favicon} />
              <span className="truncate">{bm.title}</span>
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
              className="w-full px-2.5 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-chrome outline-none focus:border-accent"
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
              className={`w-full px-2.5 py-1.5 rounded-xl bg-chrome-bg border text-chrome font-mono outline-none focus:border-accent ${
                editUrlError ? 'border-[var(--aether-danger-border)]' : 'border-chrome'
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
              className="w-full px-2.5 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-chrome outline-none focus:border-accent"
            />
          </label>
          <div className="flex items-center justify-end gap-2 pt-1">
            <button
              type="button"
              onClick={() => {
                setEditingBm(null);
                setEditUrlError('');
              }}
              className="px-3 py-1.5 rounded-xl bg-chrome-elevated border border-chrome hover:bg-chrome-hover text-chrome font-medium"
            >
              {t('common.cancel')}
            </button>
            <button
              type="submit"
              className="px-3.5 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] font-semibold hover:opacity-90"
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
