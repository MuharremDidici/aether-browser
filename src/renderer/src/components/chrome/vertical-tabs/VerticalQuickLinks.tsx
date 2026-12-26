import React, { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  ChevronDown,
  ChevronRight,
  Pencil,
  Pin,
  Plus,
  X,
} from 'lucide-react';
import type { Tab } from '@shared/types';
import {
  TabsCoreContext,
  TabsListContext,
  useApi,
  useToast,
} from '../../../store/useBrowserStore';
import { tl, useI18n } from '../../../i18n';
import {
  getHostname,
  isInternalUrl,
  isSafeChromeImageSrc,
  isSafeNavigationUrl,
} from '../../../utils/format';
import { SHARED_DIAL_COLORS } from '../../../utils/theme';
import {
  DIAL_COLORS,
  QUICK_DIALS_KEY,
  loadQuickDials,
  normalizeQuickDialUrl,
  saveQuickDials,
  type QuickDial,
} from '../../pages/newtab/ntpTypes';
import { SiteFavicon } from '../SiteFavicon';

const QUICK_LINKS_OPEN_KEY = 'aether.sidebar.quickLinksOpen';
const MAX_VISIBLE_QUICK_LINKS = 8;

function loadQuickLinksOpen(): boolean {
  try {
    const raw = localStorage.getItem(QUICK_LINKS_OPEN_KEY);
    if (raw === 'false') return false;
  } catch {
    // ignore storage errors
  }
  return true;
}

function persistQuickLinksOpen(open: boolean): void {
  try {
    localStorage.setItem(QUICK_LINKS_OPEN_KEY, String(open));
  } catch {
    // ignore storage errors
  }
}

function sanitizeIncomingDials(items: QuickDial[]): QuickDial[] {
  const safe: QuickDial[] = [];
  for (const item of items) {
    if (!item || typeof item.id !== 'string' || typeof item.url !== 'string') continue;
    const normalized = normalizeQuickDialUrl(item.url);
    if (!normalized || !isSafeNavigationUrl(normalized)) continue;
    const title = (item.title ?? '').trim() || getHostname(normalized);
    const favicon =
      typeof item.favicon === 'string' && isSafeChromeImageSrc(item.favicon)
        ? item.favicon
        : undefined;
    safe.push({
      ...item,
      title,
      url: normalized,
      ...(favicon ? { favicon } : { favicon: undefined }),
    });
  }
  return safe;
}

function normalizeComparisonUrl(raw: string): string {
  try {
    const u = new URL(raw);
    return `${u.origin}${u.pathname.replace(/\/+$/, '')}${u.search}`.toLowerCase();
  } catch {
    return raw.trim().toLowerCase().replace(/\/+$/, '');
  }
}

function extractCanonicalOrigin(raw: string): string {
  try {
    const u = new URL(raw);
    if (u.protocol !== 'http:' && u.protocol !== 'https:') return '';
    return `${u.protocol}//${u.hostname.replace(/^www\./i, '').toLowerCase()}${u.port ? `:${u.port}` : ''}`;
  } catch {
    return '';
  }
}

interface VerticalQuickLinksProps {
  activeTab: Tab | null;
  verticalTabsCollapsed: boolean;
  isNarrowWidth: boolean;
  ecoReducedMotion?: boolean;
}

export const VerticalQuickLinks: React.FC<VerticalQuickLinksProps> = React.memo(
  ({ activeTab, verticalTabsCollapsed, isNarrowWidth, ecoReducedMotion = false }) => {
    const api = useApi();
    const tabsListCtx = useContext(TabsListContext);
    const tabsCoreCtx = useContext(TabsCoreContext);
    const workspaceTabs = tabsListCtx?.workspaceTabs ?? tabsCoreCtx?.workspaceTabs ?? [];
    const { showToast } = useToast();
    const { t } = useI18n();
    const instanceIdRef = useRef(
      `sidebar-ql-${Math.random().toString(36).slice(2, 10)}`
    );
    const urlInputRef = useRef<HTMLInputElement>(null);

    const [dials, setDials] = useState<QuickDial[]>(() => sanitizeIncomingDials(loadQuickDials()));
    const [isOpen, setIsOpen] = useState<boolean>(() => loadQuickLinksOpen());
    const [addOpen, setAddOpen] = useState(false);
    const [editingDialId, setEditingDialId] = useState<string | null>(null);
    const [draggingDialId, setDraggingDialId] = useState<string | null>(null);
    const [titleDraft, setTitleDraft] = useState('');
    const [urlDraft, setUrlDraft] = useState('');
    const [formError, setFormError] = useState<string | null>(null);

    useEffect(() => {
      const onDialsChanged = (e: Event) => {
        const detail = (e as CustomEvent<{ sourceId?: string; dials?: QuickDial[] }>).detail;
        if (!detail || detail.sourceId === instanceIdRef.current) return;
        if (Array.isArray(detail.dials)) {
          setDials(sanitizeIncomingDials(detail.dials));
        }
      };
      const onStorage = (e: StorageEvent) => {
        if (e.key === QUICK_DIALS_KEY) {
          setDials(sanitizeIncomingDials(loadQuickDials()));
        }
      };
      window.addEventListener('aether:quick-dials-changed', onDialsChanged);
      window.addEventListener('storage', onStorage);
      return () => {
        window.removeEventListener('aether:quick-dials-changed', onDialsChanged);
        window.removeEventListener('storage', onStorage);
      };
    }, []);

    const commitDials = useCallback((next: QuickDial[]) => {
      const safe = sanitizeIncomingDials(next);
      setDials(safe);
      saveQuickDials(safe);
      if (typeof window !== 'undefined') {
        window.dispatchEvent(
          new CustomEvent('aether:quick-dials-changed', {
            detail: { sourceId: instanceIdRef.current, dials: safe },
          })
        );
      }
    }, []);

    const canPinActiveSite = useMemo(() => {
      if (!activeTab?.url || !isSafeNavigationUrl(activeTab.url)) return false;
      if (!/^https?:\/\//i.test(activeTab.url)) return false;
      const targetNorm = normalizeComparisonUrl(activeTab.url);
      return !dials.some((d) => normalizeComparisonUrl(d.url) === targetNorm);
    }, [activeTab?.url, dials]);

    const closeForm = useCallback(() => {
      setAddOpen(false);
      setEditingDialId(null);
      setTitleDraft('');
      setUrlDraft('');
      setFormError(null);
    }, []);

    const handleToggleFold = useCallback(() => {
      setIsOpen((prev) => {
        const next = !prev;
        persistQuickLinksOpen(next);
        if (!next) closeForm();
        return next;
      });
    }, [closeForm]);

    const handleToggleAdd = useCallback(() => {
      setFormError(null);
      if (addOpen && !editingDialId) {
        closeForm();
        return;
      }
      setEditingDialId(null);
      setTitleDraft('');
      setUrlDraft('');
      setIsOpen(true);
      persistQuickLinksOpen(true);
      setAddOpen(true);
      window.requestAnimationFrame(() => urlInputRef.current?.focus());
    }, [addOpen, editingDialId, closeForm]);

    const handleStartEditDial = useCallback(
      (dial: QuickDial, e?: React.MouseEvent) => {
        e?.preventDefault();
        e?.stopPropagation();
        setFormError(null);
        setEditingDialId(dial.id);
        setTitleDraft(dial.title);
        setUrlDraft(dial.url);
        setIsOpen(true);
        persistQuickLinksOpen(true);
        setAddOpen(true);
        window.requestAnimationFrame(() => urlInputRef.current?.focus());
      },
      []
    );

    const handleMoveDial = useCallback(
      (id: string, delta: -1 | 1) => {
        const idx = dials.findIndex((d) => d.id === id);
        if (idx === -1) return;
        const targetIdx = idx + delta;
        if (targetIdx < 0 || targetIdx >= dials.length) return;
        const next = [...dials];
        const [moved] = next.splice(idx, 1);
        if (!moved) return;
        next.splice(targetIdx, 0, moved);
        commitDials(next);
      },
      [commitDials, dials]
    );

    const handleDropDial = useCallback(
      (sourceId: string, targetId: string) => {
        if (!sourceId || !targetId || sourceId === targetId) return;
        const fromIdx = dials.findIndex((d) => d.id === sourceId);
        const toIdx = dials.findIndex((d) => d.id === targetId);
        if (fromIdx === -1 || toIdx === -1) return;
        const next = [...dials];
        const [moved] = next.splice(fromIdx, 1);
        if (!moved) return;
        next.splice(toIdx, 0, moved);
        commitDials(next);
      },
      [commitDials, dials]
    );

    const handleOpenDial = useCallback(
      (dial: QuickDial, e: React.MouseEvent<HTMLButtonElement>) => {
        if (!isSafeNavigationUrl(dial.url)) return;
        const forceNewTab = e.ctrlKey || e.metaKey;

        // Focus existing open tab in current workspace on normal click (avoid duplicate tabs)
        if (!forceNewTab && workspaceTabs.length > 0) {
          const targetNorm = normalizeComparisonUrl(dial.url);
          const targetOrigin = extractCanonicalOrigin(dial.url);
          const exactMatch = workspaceTabs.find(
            (tab) => !isInternalUrl(tab.url) && normalizeComparisonUrl(tab.url) === targetNorm
          );
          const originMatch =
            !exactMatch && targetOrigin
              ? workspaceTabs.find(
                  (tab) => !isInternalUrl(tab.url) && extractCanonicalOrigin(tab.url) === targetOrigin
                )
              : undefined;
          const matchingTab = exactMatch ?? originMatch;
          if (matchingTab) {
            void api.tabs
              .activate(matchingTab.id)
              .catch(() => showToast(t('common.actionFailed'), 'error'));
            return;
          }
        }

        const isOnNewTab =
          Boolean(activeTab) &&
          isInternalUrl(activeTab!.url) &&
          /^aether:\/\/newtab(?:[/?#]|$)/i.test(activeTab!.url.trim());
        const action =
          activeTab && isOnNewTab && !forceNewTab
            ? api.tabs.navigate(activeTab.id, dial.url)
            : api.tabs.create({ url: dial.url, activate: true });
        void action.catch(() => showToast(t('common.actionFailed'), 'error'));
      },
      [activeTab, api, showToast, t, workspaceTabs]
    );

    const handleAuxClickDial = useCallback(
      (dial: QuickDial, e: React.MouseEvent<HTMLButtonElement>) => {
        if (e.button !== 1) return;
        e.preventDefault();
        if (!isSafeNavigationUrl(dial.url)) return;
        void api.tabs
          .create({ url: dial.url, activate: false })
          .catch(() => showToast(t('common.actionFailed'), 'error'));
      },
      [api, showToast, t]
    );

    const handleRemoveDial = useCallback(
      (id: string, e: React.MouseEvent<HTMLButtonElement>) => {
        e.preventDefault();
        e.stopPropagation();
        if (editingDialId === id) {
          closeForm();
        }
        commitDials(dials.filter((d) => d.id !== id));
      },
      [closeForm, commitDials, dials, editingDialId]
    );

    const handlePinActiveSite = useCallback(() => {
      if (!activeTab || !canPinActiveSite || !isSafeNavigationUrl(activeTab.url)) return;
      const safeUrl = normalizeQuickDialUrl(activeTab.url);
      if (!safeUrl || !isSafeNavigationUrl(safeUrl)) return;
      const hostname = getHostname(safeUrl);
      const title = (activeTab.title ?? '').trim() || hostname;
      const safeFavicon =
        activeTab.favicon && isSafeChromeImageSrc(activeTab.favicon)
          ? activeTab.favicon
          : undefined;
      const newDial: QuickDial = {
        id: `d-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
        title,
        url: safeUrl,
        color: DIAL_COLORS[dials.length % DIAL_COLORS.length] ?? SHARED_DIAL_COLORS[0],
        badge: title.slice(0, 2).toUpperCase(),
        ...(safeFavicon ? { favicon: safeFavicon } : {}),
      };
      commitDials([newDial, ...dials]);
      closeForm();
    }, [activeTab, canPinActiveSite, closeForm, commitDials, dials]);

    const handleSubmitForm = useCallback(
      (e: React.FormEvent) => {
        e.preventDefault();
        const normalized = normalizeQuickDialUrl(urlDraft);
        if (!normalized || !isSafeNavigationUrl(normalized)) {
          setFormError(t('newtab.invalidUrl'));
          return;
        }
        const hostname = getHostname(normalized);
        const trimmedTitle = titleDraft.trim();

        if (editingDialId) {
          const next = dials.map((d) => {
            if (d.id !== editingDialId) return d;
            const urlChanged = normalizeComparisonUrl(d.url) !== normalizeComparisonUrl(normalized);
            const nextTitle = trimmedTitle || hostname;
            return {
              ...d,
              title: nextTitle,
              url: normalized,
              badge: nextTitle.slice(0, 2).toUpperCase(),
              ...(urlChanged ? { favicon: undefined } : {}),
            };
          });
          commitDials(next);
          closeForm();
          return;
        }

        const targetNorm = normalizeComparisonUrl(normalized);
        const existingIndex = dials.findIndex(
          (d) => normalizeComparisonUrl(d.url) === targetNorm
        );
        if (existingIndex !== -1) {
          const existing = dials[existingIndex]!;
          const updated: QuickDial = {
            ...existing,
            title: trimmedTitle || existing.title,
            url: normalized,
          };
          const rest = dials.filter((_, idx) => idx !== existingIndex);
          commitDials([updated, ...rest]);
        } else {
          const title = trimmedTitle || hostname;
          const newDial: QuickDial = {
            id: `d-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
            title,
            url: normalized,
            color: DIAL_COLORS[dials.length % DIAL_COLORS.length] ?? SHARED_DIAL_COLORS[0],
            badge: title.slice(0, 2).toUpperCase(),
          };
          commitDials([newDial, ...dials]);
        }
        closeForm();
      },
      [closeForm, commitDials, dials, editingDialId, t, titleDraft, urlDraft]
    );

    if (verticalTabsCollapsed) return null;

    const visibleDials = dials.slice(0, MAX_VISIBLE_QUICK_LINKS);
    const editingIndex = editingDialId ? dials.findIndex((d) => d.id === editingDialId) : -1;
    const editLabel = tl(t, 'quickLinks.edit', 'Edit shortcut');
    const moveLeftLabel = tl(t, 'quickLinks.moveLeft', 'Move left');
    const moveRightLabel = tl(t, 'quickLinks.moveRight', 'Move right');

    return (
      <section
        data-quick-links="true"
        aria-label={t('newtab.quickDials')}
        className="space-y-1.5 pb-2 border-b border-[color-mix(in_srgb,var(--aether-border)_72%,transparent)]"
      >
        <div className="flex items-center justify-between gap-1 px-1">
          <button
            type="button"
            data-quick-links-toggle="true"
            aria-expanded={isOpen}
            onClick={handleToggleFold}
            className="inline-flex items-center gap-1 min-w-0 rounded-ae-sm px-0.5 py-0.5 text-start text-chrome-muted hover:text-chrome transition-colors duration-ae-micro ease-ae-out focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
          >
            {isOpen ? (
              <ChevronDown className="w-3 h-3 shrink-0 opacity-75" strokeWidth={1.75} />
            ) : (
              <ChevronRight className="w-3 h-3 shrink-0 opacity-75 rtl:rotate-180" strokeWidth={1.75} />
            )}
            <span className="aether-sidebar-eyebrow truncate">{t('newtab.quickDials')}</span>
          </button>
          <button
            type="button"
            aria-label={t('newtab.addShortcut')}
            aria-expanded={addOpen && !editingDialId}
            title={t('newtab.addShortcut')}
            onClick={handleToggleAdd}
            className={`btn-ghost w-6 h-6 rounded-ae-sm shrink-0 transition-[background-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.92] ${
              addOpen && !editingDialId
                ? 'bg-accent-soft text-accent'
                : 'text-chrome-muted hover:text-chrome'
            }`}
          >
            <Plus className="w-3 h-3" strokeWidth={1.75} />
          </button>
        </div>

        {isOpen && visibleDials.length > 0 && (
          <div
            className={`grid gap-1.5 ${isNarrowWidth ? 'grid-cols-3' : 'grid-cols-4'}`}
          >
            {visibleDials.map((dial) => {
              const host = getHostname(dial.url);
              const tooltip = host ? `${dial.title} — ${host}` : dial.title;
              const isEditingThis = editingDialId === dial.id;
              return (
                <div
                  key={dial.id}
                  draggable
                  onDragStart={(e) => {
                    setDraggingDialId(dial.id);
                    e.dataTransfer.effectAllowed = 'move';
                    e.dataTransfer.setData('text/plain', dial.id);
                  }}
                  onDragOver={(e) => {
                    if (draggingDialId && draggingDialId !== dial.id) {
                      e.preventDefault();
                      e.dataTransfer.dropEffect = 'move';
                    }
                  }}
                  onDrop={(e) => {
                    e.preventDefault();
                    const srcId = draggingDialId || e.dataTransfer.getData('text/plain');
                    handleDropDial(srcId, dial.id);
                    setDraggingDialId(null);
                  }}
                  onDragEnd={() => setDraggingDialId(null)}
                  className={`relative group ${draggingDialId === dial.id ? 'opacity-60' : ''}`}
                >
                  <button
                    type="button"
                    aria-label={dial.title}
                    title={tooltip}
                    onClick={(e) => handleOpenDial(dial, e)}
                    onContextMenu={(e) => handleStartEditDial(dial, e)}
                    onMouseDown={(e) => {
                      if (e.button === 1) e.preventDefault();
                    }}
                    onAuxClick={(e) => handleAuxClickDial(dial, e)}
                    className={`aether-quick-tile w-full h-10 rounded-ae-lg border bg-[color-mix(in_srgb,var(--aether-tonal-surface-lowest)_72%,transparent)] hover:bg-tonal-surface-lowest hover:border-chrome-strong flex items-center justify-center shadow-ae-rest active:scale-[0.95] transition-[background-color,border-color,transform] duration-ae-micro ease-ae-out focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent ${
                      isEditingThis
                        ? 'border-accent ring-1 ring-inset ring-accent/40'
                        : 'border-[color-mix(in_srgb,var(--aether-border)_82%,transparent)]'
                    }`}
                  >
                    <SiteFavicon
                      src={dial.favicon}
                      url={dial.url}
                      title={dial.title}
                      size="lg"
                      framed
                      borderless
                      reducedMotion={ecoReducedMotion}
                    />
                  </button>
                  <button
                    type="button"
                    aria-label={`${editLabel}: ${dial.title}`}
                    title={editLabel}
                    onClick={(e) => handleStartEditDial(dial, e)}
                    className="absolute -top-1.5 -start-1.5 w-6 h-6 rounded-full bg-[var(--aether-elevated)] border border-chrome text-chrome-muted hover:text-accent hover:border-accent flex items-center justify-center opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus-visible:opacity-100 transition-opacity duration-ae-micro ease-ae-out focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
                  >
                    <Pencil className="w-2.5 h-2.5" strokeWidth={1.75} />
                  </button>
                  <button
                    type="button"
                    aria-label={`${t('common.delete')}: ${dial.title}`}
                    title={t('common.delete')}
                    onClick={(e) => handleRemoveDial(dial.id, e)}
                    className="absolute -top-1.5 -end-1.5 w-6 h-6 rounded-full bg-[var(--aether-elevated)] border border-chrome text-chrome-muted hover:text-status-danger-fg hover:border-status-danger-border flex items-center justify-center opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus-visible:opacity-100 transition-opacity duration-ae-micro ease-ae-out focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
                  >
                    <X className="w-3 h-3" strokeWidth={1.75} />
                  </button>
                </div>
              );
            })}
          </div>
        )}

        {addOpen && (
          <form
            data-quick-links-form="true"
            onSubmit={handleSubmitForm}
            onKeyDown={(e) => {
              if (e.key === 'Escape') {
                e.stopPropagation();
                closeForm();
              }
            }}
            className="mx-0.5 p-2 rounded-ae-xl bg-tonal-surface border border-chrome space-y-1.5"
          >
            {!editingDialId && canPinActiveSite && activeTab && (
              <button
                type="button"
                onClick={handlePinActiveSite}
                className="w-full flex items-center gap-1.5 px-2 py-1 rounded-ae-md bg-[color-mix(in_srgb,var(--aether-accent)_10%,var(--aether-tonal-surface-lowest))] border border-[color-mix(in_srgb,var(--aether-accent)_28%,var(--aether-border))] text-caption font-semibold text-accent hover:bg-accent-soft transition-colors duration-ae-micro ease-ae-out text-start"
              >
                <Pin className="w-3 h-3 shrink-0" strokeWidth={1.75} />
                <span className="truncate flex-1">{t('quickLinks.pinActive')}</span>
                <span className="font-mono font-normal text-chrome-muted truncate max-w-[82px]">
                  {getHostname(activeTab.url)}
                </span>
              </button>
            )}
            {editingDialId && editingIndex >= 0 && (
              <div className="flex items-center justify-between gap-1 pb-0.5">
                <span className="text-caption font-semibold text-chrome-secondary truncate">
                  {editLabel}
                </span>
                <div className="flex items-center gap-0.5 shrink-0">
                  <button
                    type="button"
                    disabled={editingIndex <= 0}
                    aria-label={moveLeftLabel}
                    title={moveLeftLabel}
                    onClick={() => handleMoveDial(editingDialId, -1)}
                    className="btn-ghost w-6 h-6 rounded-ae-sm text-chrome-muted hover:text-chrome disabled:opacity-35"
                  >
                    <ArrowLeft className="w-3 h-3 rtl:rotate-180" strokeWidth={1.75} />
                  </button>
                  <button
                    type="button"
                    disabled={editingIndex >= dials.length - 1}
                    aria-label={moveRightLabel}
                    title={moveRightLabel}
                    onClick={() => handleMoveDial(editingDialId, 1)}
                    className="btn-ghost w-6 h-6 rounded-ae-sm text-chrome-muted hover:text-chrome disabled:opacity-35"
                  >
                    <ArrowRight className="w-3 h-3 rtl:rotate-180" strokeWidth={1.75} />
                  </button>
                </div>
              </div>
            )}
            <input
              type="text"
              value={titleDraft}
              onChange={(e) => setTitleDraft(e.target.value)}
              placeholder={t('newtab.siteNamePlaceholder')}
              aria-label={t('newtab.siteNamePlaceholder')}
              className="w-full h-7 px-2 rounded-ae-md bg-chrome-input border border-chrome text-caption text-chrome focus-visible:outline-none placeholder:text-chrome-muted focus:border-accent"
            />
            <input
              ref={urlInputRef}
              type="text"
              value={urlDraft}
              onChange={(e) => {
                setUrlDraft(e.target.value);
                if (formError) setFormError(null);
              }}
              placeholder={t('quickLinks.urlPlaceholder')}
              aria-label={t('quickLinks.urlPlaceholder')}
              className="w-full h-7 px-2 rounded-ae-md bg-chrome-input border border-chrome text-micro font-mono text-chrome focus-visible:outline-none placeholder:text-chrome-muted focus:border-accent"
            />
            {formError && (
              <p role="alert" className="text-caption text-status-danger-fg px-0.5">
                {formError}
              </p>
            )}
            <div className="flex items-center justify-end gap-1 pt-0.5">
              <button
                type="button"
                onClick={closeForm}
                className="btn-ghost px-2 h-6 rounded-ae-sm text-caption font-medium text-chrome-muted hover:text-chrome"
              >
                {t('common.cancel')}
              </button>
              <button
                type="submit"
                className="px-2.5 h-6 rounded-ae-sm bg-tonal-indigo text-tonal-on-indigo text-caption font-semibold hover:bg-tonal-indigo-hover transition-colors duration-ae-micro ease-ae-out"
              >
                {editingDialId ? t('common.save') : t('common.add')}
              </button>
            </div>
          </form>
        )}
      </section>
    );
  }
);
VerticalQuickLinks.displayName = 'VerticalQuickLinks';
