import React, { useEffect, useState } from 'react';
import {
  Bookmark as BookmarkIcon,
  ChevronsRight,
  Copy,
  ExternalLink,
  FolderOpen,
  Trash2,
} from 'lucide-react';
import type { Bookmark } from '@shared/types';
import { useOverlay, useSettings, useTabs, useTelemetry } from '../store/useBrowserStore';
import { useI18n } from '../i18n';

export const BookmarksBar: React.FC = () => {
  const { api } = useSettings();
  const { activeTabId, bookmarks, openInternalPage, refreshBookmarks } = useTabs();
  const { pushModalOverlay, popModalOverlay } = useOverlay();
  const { showToast } = useTelemetry();
  const { t } = useI18n();
  const [ctxMenu, setCtxMenu] = useState<{ bm: Bookmark; x: number; y: number } | null>(null);
  const [overflowOpen, setOverflowOpen] = useState(false);

  useEffect(() => {
    if (!ctxMenu) return;
    pushModalOverlay();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        setCtxMenu(null);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
      popModalOverlay();
    };
  }, [ctxMenu, pushModalOverlay, popModalOverlay]);

  useEffect(() => {
    if (!overflowOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        setOverflowOpen(false);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [overflowOpen]);

  const allBarBookmarks = bookmarks.filter((b) => b.folder === 'Bookmarks Bar' || !b.folder);
  const barBookmarks = allBarBookmarks.slice(0, 16);
  const overflowBookmarks = allBarBookmarks.slice(16);

  const handleOpen = (url: string) => {
    if (activeTabId) {
      api.tabs.navigate(activeTabId, url);
    } else {
      api.tabs.create({ url, activate: true });
    }
  };

  return (
    <div className="flex items-center h-8 px-2.5 gap-1 bg-chrome-surface border-b border-chrome overflow-x-auto no-scrollbar shrink-0">
      {barBookmarks.length === 0 ? (
        <span className="text-[11px] text-chrome-muted px-1">
          {t('bookmarks.barEmpty')}
        </span>
      ) : (
        barBookmarks.map((bm) => (
          <button
            key={bm.id}
            type="button"
            onClick={() => handleOpen(bm.url)}
            onContextMenu={(e) => {
              e.preventDefault();
              setCtxMenu({ bm, x: e.clientX, y: e.clientY });
            }}
            title={`${bm.title}\n${bm.url}`}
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

      <div className="ml-auto shrink-0">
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
                onContextMenu={(e) => {
                  e.preventDefault();
                  setOverflowOpen(false);
                  setCtxMenu({ bm, x: e.clientX, y: e.clientY });
                }}
                title={`${bm.title}\n${bm.url}`}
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
                await navigator.clipboard.writeText(ctxMenu.bm.url).catch(() => {});
                showToast(t('bookmarks.copyUrl'), 'info');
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
                await api.bookmarks.remove(ctxMenu.bm.id);
                await refreshBookmarks();
                showToast(t('bookmarks.deleteBookmark'), 'info');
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
};
