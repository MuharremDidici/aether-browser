import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  BookMarked,
  BookOpen,
  Check,
  CheckCircle2,
  Circle,
  Globe,
  Loader2,
  Plus,
  RotateCcw,
  Search,
  Trash2,
  X,
} from 'lucide-react';
import type { ReadingListItem } from '@shared/types';
import { useApi, useOverlayCore, useTabsCore, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import {
  formatDate,
  getHostname,
  isInternalUrl,
  isSafeChromeImageSrc,
  isSafeNavigationUrl,
} from '../../utils/format';
import { openUrlInBrowser } from '../../utils/navigation';

type ReadingFilter = 'all' | 'unread' | 'read';
const READING_LIST_PAGE_SIZE = 50;

const FaviconBadge: React.FC<{ favicon?: string; url: string }> = ({ favicon, url }) => {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [favicon]);

  if (isSafeChromeImageSrc(favicon) && !failed) {
    return (
      <img
        src={favicon}
        alt=""
        onError={() => setFailed(true)}
        className="w-4 h-4 rounded-sm object-contain shrink-0 mt-0.5"
      />
    );
  }

  return (
    <Globe
      aria-label={getHostname(url)}
      className="w-4 h-4 text-chrome-muted shrink-0 mt-0.5"
    />
  );
};

export const ReadingListPanel: React.FC = () => {
  const api = useApi();
  const { showToast } = useToast();
  const { activeTab, activeTabId, toggleReaderMode } = useTabsCore();
  const { readerContent, setReaderContent } = useOverlayCore();
  const { t, lang } = useI18n();

  const [items, setItems] = useState<ReadingListItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState(false);
  const [openingReaderId, setOpeningReaderId] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [search, setSearch] = useState('');
  const [filter, setFilter] = useState<ReadingFilter>('all');
  const [visibleCount, setVisibleCount] = useState(READING_LIST_PAGE_SIZE);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [deletedUndo, setDeletedUndo] = useState<ReadingListItem | null>(null);
  const mountedRef = useRef(true);
  const activeTabIdRef = useRef(activeTabId);
  activeTabIdRef.current = activeTabId;
  const undoTimerRef = useRef<number | null>(null);
  const readerInFlightRef = useRef(false);
  const readerSeqRef = useRef(0);
  const mutatingIdsRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (undoTimerRef.current !== null) {
        window.clearTimeout(undoTimerRef.current);
      }
    };
  }, []);

  const counts = useMemo(() => {
    const unread = items.filter((item) => !item.isRead).length;
    return {
      all: items.length,
      unread,
      read: items.length - unread,
    };
  }, [items]);

  const filteredItems = useMemo(() => {
    const q = search.trim().toLowerCase();
    return items.filter((item) => {
      if (filter === 'unread' && item.isRead) return false;
      if (filter === 'read' && !item.isRead) return false;
      if (!q) return true;
      return (
        item.title.toLowerCase().includes(q) ||
        item.url.toLowerCase().includes(q)
      );
    });
  }, [items, filter, search]);

  useEffect(() => {
    setVisibleCount(READING_LIST_PAGE_SIZE);
  }, [search, filter]);

  const visibleItems = useMemo(
    () => filteredItems.slice(0, visibleCount),
    [filteredItems, visibleCount]
  );

  const load = useCallback(async () => {
    setLoadError(false);
    try {
      const list = await api.readingList.list();
      if (!mountedRef.current) return;
      setItems(list);
      setLoadError(false);
    } catch {
      if (!mountedRef.current) return;
      setLoadError(true);
      showToast(t('common.actionFailed'), 'error');
    } finally {
      if (mountedRef.current) {
        setLoading(false);
      }
    }
  }, [api, showToast, t]);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    const onUpdated = () => {
      void load();
    };
    window.addEventListener('aether:reading-list-updated', onUpdated);
    return () => {
      window.removeEventListener('aether:reading-list-updated', onUpdated);
    };
  }, [load]);

  const canSaveCurrent = Boolean(activeTab && !isInternalUrl(activeTab.url));

  const handleSaveCurrent = async () => {
    if (!activeTab || isInternalUrl(activeTab.url) || saving) return;
    setSaving(true);
    try {
      await api.readingList.add({
        url: activeTab.url,
        title: activeTab.title || activeTab.url,
        favicon: activeTab.favicon,
      });
      await load();
      showToast(t('readingList.savedToast'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setSaving(false);
    }
  };

  const openInReaderView = async (url: string, itemId: string) => {
    if (!isSafeNavigationUrl(url)) {
      showToast(t('reader.unavailable'), 'error');
      return;
    }
    if (readerInFlightRef.current) return;
    readerInFlightRef.current = true;
    setOpeningReaderId(itemId);
    const seq = ++readerSeqRef.current;
    try {
      if (activeTab && activeTab.url === url) {
        if (readerContent) {
          return;
        }
        await toggleReaderMode();
        return;
      }
      const created = await api.tabs.create({ url, activate: true });
      if (!created?.id || !mountedRef.current || readerSeqRef.current !== seq) return;
      let sawTargetActive = activeTabIdRef.current === created.id;
      for (let attempt = 0; attempt < 8; attempt++) {
        await new Promise((resolve) => window.setTimeout(resolve, 450));
        if (!mountedRef.current || readerSeqRef.current !== seq) return;
        if (activeTabIdRef.current === created.id) {
          sawTargetActive = true;
        } else if (sawTargetActive) {
          return;
        }
        const content = await api.tabs.getReaderContent(created.id).catch(() => null);
        if (!mountedRef.current || readerSeqRef.current !== seq) return;
        if (sawTargetActive && activeTabIdRef.current !== created.id) return;
        if (content) {
          setReaderContent(content);
          return;
        }
      }
      if (mountedRef.current && readerSeqRef.current === seq) {
        showToast(t('reader.unavailable'), 'info');
      }
    } catch {
      if (mountedRef.current && readerSeqRef.current === seq) {
        showToast(t('reader.unavailable'), 'error');
      }
    } finally {
      if (readerSeqRef.current === seq) {
        readerInFlightRef.current = false;
        if (mountedRef.current) {
          setOpeningReaderId(null);
        }
      }
    }
  };

  const handleToggleRead = async (id: string) => {
    if (mutatingIdsRef.current.has(id)) return;
    mutatingIdsRef.current.add(id);
    try {
      await api.readingList.toggleRead(id);
      await load();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      mutatingIdsRef.current.delete(id);
    }
  };

  const handleDelete = async (item: ReadingListItem) => {
    if (mutatingIdsRef.current.has(item.id)) return;
    mutatingIdsRef.current.add(item.id);
    try {
      await api.readingList.delete(item.id);
      if (!mountedRef.current) return;
      setConfirmDeleteId(null);
      setDeletedUndo(item);
      if (undoTimerRef.current !== null) {
        window.clearTimeout(undoTimerRef.current);
      }
      undoTimerRef.current = window.setTimeout(() => {
        undoTimerRef.current = null;
        if (mountedRef.current) setDeletedUndo(null);
      }, 6000);
      await load();
    } catch {
      if (mountedRef.current) {
        showToast(t('common.actionFailed'), 'error');
      }
    } finally {
      mutatingIdsRef.current.delete(item.id);
    }
  };

  const handleUndoDelete = async () => {
    const item = deletedUndo;
    if (!item) return;
    setDeletedUndo(null);
    if (undoTimerRef.current !== null) {
      window.clearTimeout(undoTimerRef.current);
      undoTimerRef.current = null;
    }
    try {
      const restored = await api.readingList.add({
        url: item.url,
        title: item.title,
        favicon: item.favicon,
      });
      if (item.isRead && restored?.id) {
        await api.readingList.toggleRead(restored.id);
      }
      await load();
    } catch {
      if (mountedRef.current) {
        showToast(t('common.actionFailed'), 'error');
      }
    }
  };

  return (
    <div className="h-full flex flex-col bg-[var(--aether-tonal-surface-low)] text-chrome">
      {/* Header */}
      <div className="px-3 py-2.5 border-b border-[var(--aether-border)] bg-[var(--aether-tonal-surface-lowest)]/75 flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-2 min-w-0">
          <div className="w-7 h-7 rounded-[10px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center shrink-0">
            <BookMarked className="w-3.5 h-3.5" />
          </div>
          <h2 className="text-[13px] font-bold truncate">{t('readingList.title')}</h2>
        </div>
        <button
          type="button"
          disabled={!canSaveCurrent || saving}
          onClick={() => void handleSaveCurrent()}
          className="inline-flex items-center gap-1 py-1.5 px-2.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[11px] font-semibold transition-opacity shrink-0 disabled:opacity-45"
        >
          <Plus className="w-3.5 h-3.5" />
          {t('readingList.saveCurrent')}
        </button>
      </div>

      <div className="flex-1 min-h-0 flex flex-col p-3 gap-2.5">
        {items.length > 0 && (
          <div className="space-y-2 shrink-0">
            <div className="flex items-center gap-2 h-8 px-2.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus-within:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]">
              <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
              <input
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder={t('readingList.searchPlaceholder')}
                aria-label={t('readingList.searchPlaceholder')}
                className="flex-1 min-w-0 bg-transparent text-[12px] outline-none placeholder:text-chrome-muted"
              />
              {search && (
                <button
                  type="button"
                  aria-label={t('common.clear')}
                  title={t('common.clear')}
                  onClick={() => setSearch('')}
                  className="p-0.5 rounded-full hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
                >
                  <X className="w-3 h-3" />
                </button>
              )}
            </div>
            <div className="grid grid-cols-3 gap-1 p-1 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]">
              {(
                [
                  { id: 'all', label: t('common.all'), count: counts.all },
                  { id: 'unread', label: t('readingList.unread'), count: counts.unread },
                  { id: 'read', label: t('readingList.read'), count: counts.read },
                ] as const
              ).map((pill) => (
                <button
                  key={pill.id}
                  type="button"
                  aria-pressed={filter === pill.id}
                  onClick={() => setFilter(pill.id)}
                  className={`py-1 px-2 rounded-[9px] text-[11px] font-semibold transition-colors tabular-nums truncate ${
                    filter === pill.id
                      ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                      : 'text-chrome-muted hover:text-chrome'
                  }`}
                >
                  {pill.label} ({pill.count})
                </button>
              ))}
            </div>
          </div>
        )}

        <div className="flex-1 overflow-y-auto space-y-2">
          {deletedUndo && (
            <div className="flex items-center justify-between gap-2 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11px]">
              <span className="truncate text-chrome-secondary">{deletedUndo.title || deletedUndo.url}</span>
              <button
                type="button"
                onClick={() => void handleUndoDelete()}
                className="inline-flex items-center gap-1 text-[var(--aether-tonal-teal)] font-semibold hover:underline shrink-0"
              >
                <RotateCcw className="w-3 h-3" />
                {t('common.undo')}
              </button>
            </div>
          )}
          {loading ? (
            <div className="space-y-2 animate-pulse" aria-busy="true">
              {[0, 1, 2].map((idx) => (
                <div
                  key={idx}
                  className="p-3 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] space-y-2"
                >
                  <div className="h-3.5 w-3/4 rounded bg-[var(--aether-tonal-surface)]" />
                  <div className="h-3 w-1/2 rounded bg-[var(--aether-tonal-surface)]" />
                </div>
              ))}
            </div>
          ) : loadError && items.length === 0 ? (
            <div className="text-center py-10 px-4 space-y-3">
              <div className="w-11 h-11 rounded-[16px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] flex items-center justify-center mx-auto text-[var(--aether-danger-fg)]">
                <BookMarked className="w-5 h-5" />
              </div>
              <p className="text-[12px] text-[var(--aether-danger-fg)] leading-relaxed">
                {t('common.actionFailed')}
              </p>
              <button
                type="button"
                onClick={() => {
                  setLoading(true);
                  void load();
                }}
                className="inline-flex items-center gap-1.5 py-1.5 px-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-chrome text-[11.5px] font-medium"
              >
                <RotateCcw className="w-3.5 h-3.5" />
                {t('common.retry')}
              </button>
            </div>
          ) : items.length === 0 ? (
            <div className="text-center py-10 px-4 space-y-3">
              <div className="w-11 h-11 rounded-[16px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] flex items-center justify-center mx-auto text-[var(--aether-tonal-teal)]">
                <BookMarked className="w-5 h-5" />
              </div>
              <p className="text-[12px] text-chrome-muted leading-relaxed">
                {t('readingList.empty')}
              </p>
              {canSaveCurrent && (
                <button
                  type="button"
                  disabled={saving}
                  onClick={() => void handleSaveCurrent()}
                  className="inline-flex items-center gap-1.5 py-2 px-3.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11.5px] font-semibold"
                >
                  <Plus className="w-3.5 h-3.5" />
                  {t('readingList.saveCurrent')}
                </button>
              )}
            </div>
          ) : filteredItems.length === 0 ? (
            <div className="text-center py-10 text-chrome-muted text-[12px] px-4">
              {t('readingList.noMatches')}
            </div>
          ) : (
            <>
              {visibleItems.map((item) => (
                <div
                  key={item.id}
                  className={`group flex items-start gap-2.5 p-3 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] hover:shadow-[var(--aether-shadow-bento)] transition-shadow ${
                    item.isRead ? 'opacity-65' : ''
                  }`}
                >
                  <button
                    type="button"
                    aria-label={item.isRead ? t('readingList.read') : t('readingList.unread')}
                    title={item.isRead ? t('readingList.read') : t('readingList.unread')}
                    onClick={() => void handleToggleRead(item.id)}
                    className="mt-0.5 text-chrome-muted hover:text-[var(--aether-tonal-teal)] shrink-0 transition-colors"
                  >
                    {item.isRead ? (
                      <CheckCircle2 className="w-4 h-4 text-[var(--aether-tonal-teal)]" />
                    ) : (
                      <Circle className="w-4 h-4" />
                    )}
                  </button>
                  <button
                    type="button"
                    onClick={() =>
                      void openUrlInBrowser(api, item.url, {
                        activeTabId,
                        onError: () => showToast(t('common.actionFailed'), 'error'),
                      })
                    }
                    className="flex-1 min-w-0 flex items-start gap-2.5 text-left cursor-pointer rounded-lg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)]"
                  >
                    <FaviconBadge favicon={item.favicon} url={item.url} />
                    <div className="flex-1 min-w-0">
                      <div
                        className={`text-[12px] font-semibold truncate text-chrome ${
                          item.isRead ? 'line-through font-normal' : ''
                        }`}
                      >
                        {item.title}
                      </div>
                      <div className="flex items-center justify-between gap-2 mt-0.5 text-[11px] text-chrome-muted">
                        <span className="truncate min-w-0 font-mono text-[var(--aether-tonal-teal)]">
                          {getHostname(item.url) || item.url}
                        </span>
                        <span className="shrink-0 tabular-nums">{formatDate(item.addedAt, lang)}</span>
                      </div>
                    </div>
                  </button>
                  <div className="flex items-center gap-0.5 shrink-0">
                    {confirmDeleteId === item.id ? (
                      <>
                        <button
                          type="button"
                          aria-label={t('common.delete')}
                          title={t('common.delete')}
                          onClick={() => void handleDelete(item)}
                          className="w-7 h-7 rounded-[8px] flex items-center justify-center bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]"
                        >
                          <Check className="w-3.5 h-3.5" />
                        </button>
                        <button
                          type="button"
                          aria-label={t('common.cancel')}
                          title={t('common.cancel')}
                          onClick={() => setConfirmDeleteId(null)}
                          className="w-7 h-7 rounded-[8px] flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)]"
                        >
                          <X className="w-3.5 h-3.5" />
                        </button>
                      </>
                    ) : (
                      <>
                        <button
                          type="button"
                          disabled={openingReaderId !== null}
                          aria-label={t('reader.title')}
                          title={t('reader.title')}
                          onClick={() => void openInReaderView(item.url, item.id)}
                          className="w-7 h-7 rounded-[8px] flex items-center justify-center opacity-70 sm:opacity-0 sm:group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 text-chrome-muted hover:text-[var(--aether-tonal-indigo)] hover:bg-[var(--aether-tonal-surface)] disabled:opacity-70"
                        >
                          {openingReaderId === item.id ? (
                            <Loader2 className="w-3.5 h-3.5 animate-spin text-[var(--aether-tonal-indigo)]" />
                          ) : (
                            <BookOpen className="w-3.5 h-3.5" />
                          )}
                        </button>
                        <button
                          type="button"
                          aria-label={t('common.delete')}
                          title={t('common.delete')}
                          onClick={() => setConfirmDeleteId(item.id)}
                          className="w-7 h-7 rounded-[8px] flex items-center justify-center opacity-70 sm:opacity-0 sm:group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 text-chrome-muted hover:bg-[var(--aether-danger-bg)] hover:text-[var(--aether-danger-fg)]"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      </>
                    )}
                  </div>
                </div>
              ))}
              {filteredItems.length > visibleItems.length && (
                <div className="flex justify-center pt-1.5">
                  <button
                    type="button"
                    onClick={() => setVisibleCount((c) => c + READING_LIST_PAGE_SIZE)}
                    className="py-1.5 px-3 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-chrome text-[11.5px] font-medium"
                  >
                    {t('common.loadMore')} ({filteredItems.length - visibleItems.length})
                  </button>
                </div>
              )}
            </>
          )}
        </div>
      </div>
    </div>
  );
};
