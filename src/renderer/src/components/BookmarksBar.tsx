import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  Bookmark as BookmarkIcon,
  ChevronsRight,
  Copy,
  ExternalLink,
  FolderOpen,
  Trash2,
} from 'lucide-react';
import type { Bookmark } from '@shared/types';
import { useBookmarks, useSettings, useTabsCore, useToast } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';

export const BookmarksBar: React.FC = React.memo(() => {
  const { api } = useSettings();
  const { activeTabId, openInternalPage } = useTabsCore();
  const { bookmarks, refreshBookmarks } = useBookmarks();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [ctxMenu, setCtxMenu] = useState<{ bm: Bookmark; x: number; y: number } | null>(null);
  const [overflowOpen, setOverflowOpen] = useState(false);
  const barRef = useRef<HTMLDivElement>(null);
  const measureRef = useRef<HTMLDivElement>(null);
  const allBookmarksRef = useRef<HTMLDivElement>(null);
  const overflowMenuRef = useRef<HTMLDivElement>(null);
  const ctxMenuRef = useRef<HTMLDivElement>(null);

  useFocusTrap(overflowOpen, overflowMenuRef, {
    onEscape: () => setOverflowOpen(false),
  });
  useFocusTrap(Boolean(ctxMenu), ctxMenuRef, {
    onEscape: () => setCtxMenu(null),
  });

  useEffect(() => {
    return api.on.dismissOverlays(() => {
      setOverflowOpen(false);
      setCtxMenu(null);
    });
  }, [api]);

  const allBarBookmarks = bookmarks.filter((b) => b.folder === 'Bookmarks Bar' || !b.folder);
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
    const horizontalChrome = 28; // px-2.5 + gap buffers
    const moreBtnReserve = 52;
    const availWithoutMore = Math.max(0, barWidth - horizontalChrome - rightWidth);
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
  }, [allBarBookmarks.length]);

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

  const handleOpen = (url: string) => {
    if (activeTabId) {
      api.tabs.navigate(activeTabId, url);
    } else {
      api.tabs.create({ url, activate: true });
    }
  };

  const handleOpenBackground = (url: string) => {
    void api.tabs.create({ url, activate: false });
  };

  return (
    <div
      ref={barRef}
      className="relative flex items-center h-8 px-2.5 gap-1 bg-chrome-surface border-b border-chrome overflow-hidden shrink-0"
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

      {allBarBookmarks.length === 0 ? (
        <span className="text-[11px] text-chrome-muted px-1">
          {t('bookmarks.barEmpty')}
        </span>
      ) : (
        barBookmarks.map((bm) => (
          <button
            key={bm.id}
            type="button"
            onClick={() => handleOpen(bm.url)}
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
            {bm.favicon ? (
              <img src={bm.favicon} alt="" className="w-3.5 h-3.5 rounded-sm shrink-0" />
            ) : (
              <BookmarkIcon className="w-3 h-3 text-accent shrink-0" />
            )}
            <span className="truncate">{bm.title}</span>
          </button>
        ))
      )}

      {overflowBookmarks.length > 0 && (
        <button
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
          onClick={() => openInternalPage('bookmarks')}
          className="flex items-center gap-1 h-6 px-2 rounded-md text-[11px] text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
        >
          <FolderOpen className="w-3 h-3" />
          {t('bookmarks.allBookmarks')}
        </button>
      </div>

      {/* Overflow Bookmarks Popover (>>) */}
      {overflowOpen && overflowBookmarks.length > 0 && (
        <div
          className="fixed inset-0 z-50"
          onClick={() => setOverflowOpen(false)}
          onContextMenu={(e) => {
            e.preventDefault();
            setOverflowOpen(false);
          }}
        >
          <div
            ref={overflowMenuRef}
            role="menu"
            aria-label={t('bookmarks.more')}
            data-aether-cutout="true"
            data-cutout-interactive="true"
            className="surface-popover fixed top-[calc(var(--aether-chrome-top)+34px)] right-2 w-64 max-w-[calc(100vw-16px)] max-h-[60vh] overflow-y-auto rounded-xl bg-chrome-surface border border-chrome py-1.5 text-[12px] text-chrome"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="px-3 py-1 text-[10px] font-semibold uppercase tracking-wider text-chrome-muted">
              {t('bookmarks.more')} ({overflowBookmarks.length})
            </div>
            {overflowBookmarks.map((bm) => (
              <button
                key={bm.id}
                type="button"
                onClick={() => {
                  handleOpen(bm.url);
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
                {bm.favicon ? (
                  <img src={bm.favicon} alt="" className="w-3.5 h-3.5 rounded-sm shrink-0" />
                ) : (
                  <BookmarkIcon className="w-3.5 h-3.5 text-accent shrink-0" />
                )}
                <span className="truncate">{bm.title}</span>
              </button>
            ))}
          </div>
        </div>
      )}

      {/* Right-Click Bookmark Context Menu */}
      {ctxMenu && (
        <div
          className="fixed inset-0 z-50"
          onClick={() => setCtxMenu(null)}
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
              top: Math.max(8, Math.min(ctxMenu.y, window.innerHeight - 140)),
            }}
            onClick={(e) => e.stopPropagation()}
          >
            <button
              type="button"
              onClick={() => {
                api.tabs.create({ url: ctxMenu.bm.url, activate: true });
                setCtxMenu(null);
              }}
              className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-chrome-hover text-left"
            >
              <ExternalLink className="w-3.5 h-3.5 text-chrome-muted" />
              {t('bookmarks.openNewTab')}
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
              className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-rose-500/20 text-[var(--aether-danger-fg)] text-left"
            >
              <Trash2 className="w-3.5 h-3.5" />
              {t('bookmarks.deleteBookmark')}
            </button>
          </div>
        </div>
      )}
    </div>
  );
});

BookmarksBar.displayName = 'BookmarksBar';
