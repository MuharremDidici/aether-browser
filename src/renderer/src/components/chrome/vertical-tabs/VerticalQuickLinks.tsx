import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ChevronDown, ChevronRight, Pin, Plus, X } from 'lucide-react';
import type { Tab } from '@shared/types';
import { useApi, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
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

interface VerticalQuickLinksProps {
  activeTab: Tab | null;
  verticalTabsCollapsed: boolean;
  isNarrowWidth: boolean;
  ecoReducedMotion?: boolean;
}

export const VerticalQuickLinks: React.FC<VerticalQuickLinksProps> = React.memo(
  ({ activeTab, verticalTabsCollapsed, isNarrowWidth, ecoReducedMotion = false }) => {
    const api = useApi();
    const { showToast } = useToast();
    const { t } = useI18n();
    const instanceIdRef = useRef(
      `sidebar-ql-${Math.random().toString(36).slice(2, 10)}`
    );
    const urlInputRef = useRef<HTMLInputElement>(null);

    const [dials, setDials] = useState<QuickDial[]>(() => sanitizeIncomingDials(loadQuickDials()));
    const [isOpen, setIsOpen] = useState<boolean>(() => loadQuickLinksOpen());
    const [addOpen, setAddOpen] = useState(false);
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

    const handleToggleFold = useCallback(() => {
      setIsOpen((prev) => {
        const next = !prev;
        persistQuickLinksOpen(next);
        if (!next) setAddOpen(false);
        return next;
      });
    }, []);

    const handleToggleAdd = useCallback(() => {
      setFormError(null);
      setAddOpen((prev) => {
        const next = !prev;
        if (next) {
          setIsOpen(true);
          persistQuickLinksOpen(true);
          window.requestAnimationFrame(() => urlInputRef.current?.focus());
        }
        return next;
      });
    }, []);

    const handleOpenDial = useCallback(
      (dial: QuickDial, e: React.MouseEvent<HTMLButtonElement>) => {
        if (!isSafeNavigationUrl(dial.url)) return;
        const openInNewTab = e.ctrlKey || e.metaKey;
        const isOnNewTab =
          Boolean(activeTab) &&
          isInternalUrl(activeTab!.url) &&
          /^aether:\/\/newtab(?:[/?#]|$)/i.test(activeTab!.url.trim());
        const action =
          activeTab && isOnNewTab && !openInNewTab
            ? api.tabs.navigate(activeTab.id, dial.url)
            : api.tabs.create({ url: dial.url, activate: true });
        void action.catch(() => showToast(t('common.actionFailed'), 'error'));
      },
      [activeTab, api, showToast, t]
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
        commitDials(dials.filter((d) => d.id !== id));
      },
      [commitDials, dials]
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
      setTitleDraft('');
      setUrlDraft('');
      setFormError(null);
      setAddOpen(false);
    }, [activeTab, canPinActiveSite, commitDials, dials]);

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
        setTitleDraft('');
        setUrlDraft('');
        setFormError(null);
        setAddOpen(false);
      },
      [commitDials, dials, t, titleDraft, urlDraft]
    );

    if (verticalTabsCollapsed) return null;

    const visibleDials = dials.slice(0, MAX_VISIBLE_QUICK_LINKS);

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
            aria-expanded={addOpen}
            title={t('newtab.addShortcut')}
            onClick={handleToggleAdd}
            className={`btn-ghost w-6 h-6 rounded-ae-sm shrink-0 transition-[background-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.92] ${
              addOpen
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
              return (
                <div key={dial.id} className="relative group">
                  <button
                    type="button"
                    aria-label={dial.title}
                    title={tooltip}
                    onClick={(e) => handleOpenDial(dial, e)}
                    onMouseDown={(e) => {
                      if (e.button === 1) e.preventDefault();
                    }}
                    onAuxClick={(e) => handleAuxClickDial(dial, e)}
                    className="aether-quick-tile w-full h-10 rounded-ae-xl border border-[color-mix(in_srgb,var(--aether-border)_82%,transparent)] bg-[color-mix(in_srgb,var(--aether-tonal-surface-lowest)_72%,transparent)] hover:bg-tonal-surface-lowest hover:border-chrome-strong flex items-center justify-center shadow-ae-rest active:scale-[0.95] transition-[background-color,border-color,transform] duration-ae-micro ease-ae-out focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
                  >
                    <SiteFavicon
                      src={dial.favicon}
                      url={dial.url}
                      title={dial.title}
                      size="lg"
                      framed
                      reducedMotion={ecoReducedMotion}
                    />
                  </button>
                  <button
                    type="button"
                    aria-label={`${t('common.delete')}: ${dial.title}`}
                    title={t('common.delete')}
                    onClick={(e) => handleRemoveDial(dial.id, e)}
                    className="absolute -top-1.5 -end-1.5 w-6 h-6 rounded-full bg-[var(--aether-elevated)] border border-chrome text-chrome-muted hover:text-status-danger-fg hover:border-status-danger-border flex items-center justify-center opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus-visible:opacity-100 transition-opacity duration-ae-micro ease-ae-out focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
                  >
                    <X className="w-3 h-3" strokeWidth={2} />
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
                setAddOpen(false);
                setFormError(null);
              }
            }}
            className="mx-0.5 p-2 rounded-ae-xl bg-tonal-surface border border-chrome space-y-1.5"
          >
            {canPinActiveSite && activeTab && (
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
                onClick={() => {
                  setAddOpen(false);
                  setFormError(null);
                }}
                className="btn-ghost px-2 h-6 rounded-ae-sm text-caption font-medium text-chrome-muted hover:text-chrome"
              >
                {t('common.cancel')}
              </button>
              <button
                type="submit"
                className="px-2.5 h-6 rounded-ae-sm bg-tonal-indigo text-tonal-on-indigo text-caption font-semibold hover:bg-tonal-indigo-hover transition-colors duration-ae-micro ease-ae-out"
              >
                {t('common.add')}
              </button>
            </div>
          </form>
        )}
      </section>
    );
  }
);
VerticalQuickLinks.displayName = 'VerticalQuickLinks';
