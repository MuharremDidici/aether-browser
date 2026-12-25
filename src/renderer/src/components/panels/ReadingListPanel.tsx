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
import {
  useActiveTab,
  useApi,
  useModalOverlayState,
  useOverlayActions,
  useTabsActions,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import {
  formatDate,
  getHostname,
  isInternalUrl,
  isSafeChromeImageSrc,
  isSafeNavigationUrl,
} from '../../utils/format';
import { openUrlInBrowser } from '../../utils/navigation';
import { useLatestRef } from '../../hooks/useLatestRef';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { EmptyState } from '../ui/EmptyState';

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
        className="w-4 h-4 rounded-ae-xs object-contain shrink-0 mt-0.5"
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
  const { activeTab, activeTabId } = useActiveTab();
  const { toggleReaderMode } = useTabsActions();
  const { readerContent } = useModalOverlayState();
  const { setReaderContent } = useOverlayActions();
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
  const activeTabIdRef = useLatestRef(activeTabId);
  const undoTimerRef = useRef<number | null>(null);
  const readerWaitTimerRef = useRef<number | null>(null);
  const readerInFlightRef = useRef(false);
  const readerSeqRef = useRef(0);
  const loadSeqRef = useRef(0);
  const undoInFlightRef = useRef(false);
  const mutatingIdsRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (undoTimerRef.current !== null) {
        window.clearTimeout(undoTimerRef.current);
        undoTimerRef.current = null;
      }
      if (readerWaitTimerRef.current !== null) {
        window.clearTimeout(readerWaitTimerRef.current);
        readerWaitTimerRef.current = null;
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
    const seq = ++loadSeqRef.current;
    setLoadError(false);
    try {
      const list = await api.readingList.list();
      if (!mountedRef.current || loadSeqRef.current !== seq) return;
      setItems(list);
      setLoadError(false);
    } catch {
      if (!mountedRef.current || loadSeqRef.current !== seq) return;
      setLoadError(true);
      showToast(t('common.actionFailed'), 'error');
    } finally {
      if (mountedRef.current && loadSeqRef.current === seq) {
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
        await new Promise<void>((resolve) => {
          if (readerWaitTimerRef.current !== null) {
            window.clearTimeout(readerWaitTimerRef.current);
          }
          readerWaitTimerRef.current = window.setTimeout(() => {
            readerWaitTimerRef.current = null;
            resolve();
          }, 450);
        });
        if (!mountedRef.current || readerSeqRef.current !== seq) return;
        if (activeTabIdRef.current === created.id) {
          sawTargetActive = true;
        } else if (sawTargetActive) {
          return;
        }
        const content = await api.tabs.getReaderContent(created.id).catch((err) => {
          logIgnoredError('ReadingListPanel.getReaderContent', err);
          return null;
        });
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
    if (undoInFlightRef.current) return;
    const item = deletedUndo;
    if (!item) return;
    undoInFlightRef.current = true;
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
    } finally {
      undoInFlightRef.current = false;
    }
  };

  return (
    <div className="h-full flex flex-col bg-tonal-surface-low text-chrome">
      {/* Header */}
      <div className="px-3 py-2.5 border-b border-[var(--aether-border)] bg-tonal-surface-lowest/75 flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-2 min-w-0">
          <div className="w-7 h-7 rounded-ae-md bg-tonal-teal-soft text-tonal-on-teal-soft flex items-center justify-center shrink-0">
            <BookMarked className="w-3.5 h-3.5" />
          </div>
          <h2 className="text-body font-bold truncate">{t('readingList.title')}</h2>
        </div>
        <button
          type="button"
          disabled={!canSaveCurrent || saving}
          onClick={() => void handleSaveCurrent()}
          className="inline-flex items-center gap-1 py-1.5 px-2.5 rounded-ae-lg bg-tonal-indigo text-tonal-on-indigo hover:opacity-95 text-micro font-semibold transition-opacity shrink-0 disabled:opacity-45"
        >
          <Plus className="w-3.5 h-3.5" />
          {t('readingList.saveCurrent')}
        </button>
      </div>

      <div className="flex-1 min-h-0 flex flex-col p-3 gap-2.5">
        {items.length > 0 && (
          <div className="space-y-2 shrink-0">
            <div className="flex items-center gap-2 h-8 px-2.5 rounded-ae-lg bg-tonal-tile border border-transparent focus-within:border-accent shadow-ae-rest">
              <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
              <input
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder={t('readingList.searchPlaceholder')}
                aria-label={t('readingList.searchPlaceholder')}
                className="flex-1 min-w-0 bg-transparent text-caption focus-visible:outline-none placeholder:text-chrome-muted"
              />
              {search && (
                <button
                  type="button"
                  aria-label={t('common.clear')}
                  title={t('common.clear')}
                  onClick={() => setSearch('')}
                  className="min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-tonal-surface text-chrome-muted hover:text-chrome"
                >
                  <X className="w-3 h-3" />
                </button>
              )}
            </div>
            <div className="grid grid-cols-3 gap-0.5 p-0.5 rounded-ae-md bg-tonal-tile shadow-ae-rest">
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
                  className={`py-1 px-2 rounded-ae-sm text-micro font-semibold transition-colors tabular-nums truncate ${
                    filter === pill.id
                      ? 'bg-tonal-indigo text-tonal-on-indigo'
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
            <div className="flex items-center justify-between gap-2 px-3 py-1.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-micro">
              <span className="truncate text-chrome-secondary">{deletedUndo.title || deletedUndo.url}</span>
              <button
                type="button"
                onClick={() => void handleUndoDelete()}
                className="inline-flex items-center gap-1 text-tonal-teal font-semibold hover:underline shrink-0"
              >
                <RotateCcw className="w-3 h-3" />
                {t('common.undo')}
              </button>
            </div>
          )}
          {loading ? (
            <div className="space-y-2 animate-pulse motion-reduce:animate-none" aria-busy="true">
              {[0, 1, 2].map((idx) => (
                <div
                  key={idx}
                  className="p-3 rounded-ae-lg bg-tonal-tile shadow-ae-rest space-y-2"
                >
                  <div className="h-3.5 w-3/4 rounded-ae-xs bg-tonal-surface" />
                  <div className="h-3 w-1/2 rounded-ae-xs bg-tonal-surface" />
                </div>
              ))}
            </div>
          ) : loadError && items.length === 0 ? (
            <EmptyState
              compact
              icon={<BookMarked className="w-5 h-5 text-status-danger-fg" />}
              title={t('common.actionFailed')}
              action={
                <button
                  type="button"
                  onClick={() => {
                    setLoading(true);
                    void load();
                  }}
                  className="inline-flex items-center gap-1.5 py-1.5 px-3 rounded-ae-md bg-tonal-tile shadow-ae-rest text-chrome text-micro font-medium"
                >
                  <RotateCcw className="w-3.5 h-3.5" />
                  {t('common.retry')}
                </button>
              }
            />
          ) : items.length === 0 ? (
            <EmptyState
              compact
              icon={<BookMarked className="w-5 h-5 text-tonal-teal" />}
              title={t('readingList.title')}
              description={t('readingList.empty')}
              action={
                canSaveCurrent ? (
                  <button
                    type="button"
                    disabled={saving}
                    onClick={() => void handleSaveCurrent()}
                    className="inline-flex items-center gap-1.5 py-1.5 px-3 rounded-ae-md bg-tonal-indigo text-tonal-on-indigo text-micro font-semibold"
                  >
                    <Plus className="w-3.5 h-3.5" />
                    {t('readingList.saveCurrent')}
                  </button>
                ) : undefined
              }
            />
          ) : filteredItems.length === 0 ? (
            <EmptyState
              compact
              icon={<Search className="w-4 h-4" />}
              title={t('readingList.noMatches')}
            />
          ) : (
            <>
              {visibleItems.map((item) => (
                <div
                  key={item.id}
                  className={`group flex items-start gap-2.5 p-3 rounded-ae-lg bg-tonal-tile shadow-ae-rest hover:shadow-ae-bento transition-shadow ${
                    item.isRead ? 'opacity-65' : ''
                  }`}
                >
                  <button
                    type="button"
                    aria-label={item.isRead ? t('readingList.read') : t('readingList.unread')}
                    title={item.isRead ? t('readingList.read') : t('readingList.unread')}
                    onClick={() => void handleToggleRead(item.id)}
                    className="min-w-6 min-h-6 -ms-1 -mt-0.5 inline-flex items-center justify-center rounded-ae-xs text-chrome-muted hover:text-tonal-teal shrink-0 transition-colors"
                  >
                    {item.isRead ? (
                      <CheckCircle2 className="w-4 h-4 text-tonal-teal" />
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
                    className="flex-1 min-w-0 flex items-start gap-2.5 text-start cursor-pointer rounded-ae-md focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
                  >
                    <FaviconBadge favicon={item.favicon} url={item.url} />
                    <div className="flex-1 min-w-0">
                      <div
                        className={`text-caption font-semibold truncate text-chrome ${
                          item.isRead ? 'line-through font-normal' : ''
                        }`}
                      >
                        {item.title}
                      </div>
                      <div className="flex items-center justify-between gap-2 mt-0.5 text-micro text-chrome-muted">
                        <span className="truncate min-w-0 font-mono text-tonal-teal">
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
                          className="w-7 h-7 rounded-ae-sm flex items-center justify-center bg-status-danger-bg text-status-danger-fg"
                        >
                          <Check className="w-3.5 h-3.5" />
                        </button>
                        <button
                          type="button"
                          aria-label={t('common.cancel')}
                          title={t('common.cancel')}
                          onClick={() => setConfirmDeleteId(null)}
                          className="w-7 h-7 rounded-ae-sm flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-tonal-surface"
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
                          className="w-7 h-7 rounded-ae-sm flex items-center justify-center opacity-70 sm:opacity-0 sm:group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 text-chrome-muted hover:text-tonal-indigo hover:bg-tonal-surface disabled:opacity-70"
                        >
                          {openingReaderId === item.id ? (
                            <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none text-tonal-indigo" />
                          ) : (
                            <BookOpen className="w-3.5 h-3.5" />
                          )}
                        </button>
                        <button
                          type="button"
                          aria-label={t('common.delete')}
                          title={t('common.delete')}
                          onClick={() => setConfirmDeleteId(item.id)}
                          className="w-7 h-7 rounded-ae-sm flex items-center justify-center opacity-70 sm:opacity-0 sm:group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 text-chrome-muted hover:bg-status-danger-bg hover:text-status-danger-fg"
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
                    className="py-1.5 px-3 rounded-ae-md bg-tonal-tile hover:bg-tonal-surface shadow-ae-rest text-chrome text-micro font-medium"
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
