import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { FloatingLayerPortal } from './FloatingLayerPortal';
import {
  Columns2,
  Globe,
  Layers,
  Moon,
  Search,
  Shield,
  Volume2,
  VolumeX,
  X,
} from 'lucide-react';
import { AetherMonogram } from './chrome/AetherMonogram';
import { useApi, useOverlayCore, useTabsCore, useToast } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { formatKB, fuzzyMatch, getHostname, isInternalUrl, isSafeChromeImageSrc } from '../utils/format';
import { getContrastTextColor, getGroupColorHex } from '../utils/theme';
import { getLocalizedWorkspaceName } from './TabItem';

const SWITCHER_CARD_CONTAINMENT: React.CSSProperties = {
  contentVisibility: 'auto',
  containIntrinsicSize: 'auto 116px',
};

function isSafeTabThumbnailSrc(src?: string | null): src is string {
  if (typeof src !== 'string') return false;
  const trimmed = src.trim();
  if (!trimmed || /[\u0000-\u001f\u007f]/.test(trimmed)) return false;
  return (
    isSafeChromeImageSrc(trimmed) ||
    /^aether-chrome:\/\//i.test(trimmed) ||
    /^https:\/\/aether-chrome\.localhost\//i.test(trimmed)
  );
}

const SwitcherCardThumbnail: React.FC<{
  thumbnailUrl?: string;
  title: string;
}> = ({ thumbnailUrl, title }) => {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [thumbnailUrl]);

  if (!isSafeTabThumbnailSrc(thumbnailUrl) || failed) {
    return null;
  }

  return (
    <div className="mt-2.5 w-full aspect-[16/10] rounded-xl overflow-hidden border border-chrome bg-chrome-surface">
      <img
        src={thumbnailUrl}
        alt={title}
        className="w-full h-full object-cover object-top"
        onError={() => setFailed(true)}
      />
    </div>
  );
};

const SwitcherCardIcon: React.FC<{
  url: string;
  title: string;
  favicon?: string;
  wsColor: string;
}> = ({ url, title, favicon, wsColor }) => {
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    setFailed(false);
  }, [favicon]);

  const host = getHostname(url);

  if (isInternalUrl(url)) {
    return (
      <div className="flex items-center justify-center w-8 h-8 rounded-xl bg-accent-soft text-accent shrink-0">
        <AetherMonogram size={16} />
      </div>
    );
  }

  if (isSafeChromeImageSrc(favicon) && !failed) {
    return (
      <div className="flex items-center justify-center w-8 h-8 rounded-xl bg-chrome-surface border border-chrome shrink-0">
        <img
          src={favicon}
          alt=""
          className="w-4 h-4 rounded-sm object-contain"
          onError={() => setFailed(true)}
        />
      </div>
    );
  }

  return (
    <div
      className="flex items-center justify-center w-8 h-8 rounded-xl text-[12px] font-bold shrink-0"
      style={{ backgroundColor: wsColor, color: getContrastTextColor(wsColor) }}
    >
      {(title || host || 'A').charAt(0).toUpperCase() || <Globe className="w-4 h-4" />}
    </div>
  );
};

export const VisualTabSwitcher: React.FC = () => {
  const api = useApi();
  const { tabs, activeTabId, activeWorkspaceId, workspaces } = useTabsCore();
  const { visualSwitcherOpen, setVisualSwitcherOpen } = useOverlayCore();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [selectedIdx, setSelectedIdx] = useState(0);
  const [filterQuery, setFilterQuery] = useState('');
  const [scopeFilter, setScopeFilter] = useState<string>('all');
  const dialogRef = useRef<HTMLDivElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const gridRef = useRef<HTMLDivElement>(null);
  const cardRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const activeTabIdRef = useRef(activeTabId);
  activeTabIdRef.current = activeTabId;

  const filteredTabs = useMemo(() => {
    let base = tabs;
    if (scopeFilter === 'audible') {
      base = base.filter((tab) => tab.isAudible || tab.isMuted);
    } else if (scopeFilter === 'sleeping') {
      base = base.filter((tab) => tab.isHibernated || tab.isSuspended);
    } else if (scopeFilter !== 'all') {
      base = base.filter((tab) => tab.workspaceId === scopeFilter);
    }
    const q = filterQuery.trim();
    if (!q) return base;
    return base
      .map((tab) => ({
        tab,
        score: Math.max(fuzzyMatch(q, tab.title || ''), fuzzyMatch(q, tab.url) * 0.8),
      }))
      .filter((x) => x.score > 0)
      .sort((a, b) => b.score - a.score)
      .map((x) => x.tab);
  }, [tabs, scopeFilter, filterQuery]);

  const filteredTabsRef = useRef(filteredTabs);
  filteredTabsRef.current = filteredTabs;

  useFocusTrap(visualSwitcherOpen, dialogRef, {
    initialFocusRef: searchInputRef,
    onEscape: () => setVisualSwitcherOpen(false),
  });

  const getGridCols = useCallback((): number => {
    if (gridRef.current) {
      const cols = getComputedStyle(gridRef.current)
        .gridTemplateColumns.split(' ')
        .filter((s) => s.trim().length > 0).length;
      if (cols > 0) return cols;
    }
    if (typeof window !== 'undefined') {
      if (window.innerWidth >= 768) return 3;
      if (window.innerWidth >= 640) return 2;
    }
    return 1;
  }, []);

  useEffect(() => {
    if (!visualSwitcherOpen) {
      setFilterQuery('');
      setScopeFilter('all');
      return;
    }
    const idx = Math.max(
      0,
      filteredTabsRef.current.findIndex((tab) => tab.id === activeTabIdRef.current)
    );
    setSelectedIdx(idx);
    const raf = window.requestAnimationFrame(() => {
      searchInputRef.current?.focus();
    });
    return () => window.cancelAnimationFrame(raf);
  }, [visualSwitcherOpen]);

  useEffect(() => {
    if (!visualSwitcherOpen || filteredTabs.length === 0) return;
    if (selectedIdx >= filteredTabs.length) {
      setSelectedIdx(filteredTabs.length - 1);
    }
  }, [visualSwitcherOpen, filteredTabs.length, selectedIdx]);

  useEffect(() => {
    if (!visualSwitcherOpen) return;
    cardRefs.current[selectedIdx]?.scrollIntoView({ block: 'nearest' });
  }, [visualSwitcherOpen, selectedIdx]);

  const activateTabById = useCallback(
    async (tabId: string, workspaceId?: string) => {
      try {
        if (workspaceId && workspaceId !== activeWorkspaceId) {
          await api.workspaces.switch(workspaceId);
        }
        await api.tabs.activate(tabId);
        setVisualSwitcherOpen(false);
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    },
    [activeWorkspaceId, api, setVisualSwitcherOpen, showToast, t]
  );

  useEffect(() => {
    if (!visualSwitcherOpen) return;
    const moveSelection = (nextIdx: number) => {
      setSelectedIdx(nextIdx);
      if (document.activeElement !== searchInputRef.current) {
        cardRefs.current[nextIdx]?.focus();
      }
    };
    const onKey = (e: KeyboardEvent) => {
      const currentTabs = filteredTabsRef.current;
      if (currentTabs.length === 0) return;
      const inSearchInput = document.activeElement === searchInputRef.current;
      if (e.key === 'ArrowRight' && !inSearchInput) {
        e.preventDefault();
        moveSelection((selectedIdx + 1) % currentTabs.length);
      } else if (e.key === 'ArrowLeft' && !inSearchInput) {
        e.preventDefault();
        moveSelection((selectedIdx - 1 + currentTabs.length) % currentTabs.length);
      } else if (e.key === 'ArrowDown') {
        e.preventDefault();
        const cols = getGridCols();
        moveSelection(Math.min(currentTabs.length - 1, selectedIdx + (inSearchInput ? 1 : cols)));
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        const cols = getGridCols();
        moveSelection(Math.max(0, selectedIdx - (inSearchInput ? 1 : cols)));
      } else if (e.key === 'Enter') {
        const target = currentTabs[selectedIdx];
        if (!target) return;
        const activeEl = document.activeElement;
        if (activeEl?.tagName === 'BUTTON' || activeEl?.getAttribute('role') === 'button') return;
        e.preventDefault();
        void activateTabById(target.id, target.workspaceId);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [visualSwitcherOpen, selectedIdx, activateTabById, getGridCols]);

  if (!visualSwitcherOpen) return null;

  const modalNode = (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-6 bg-black/45"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) setVisualSwitcherOpen(false);
      }}
    >
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('switcher.title')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover aether-pop-in w-full max-w-4xl max-h-[82vh] flex flex-col rounded-2xl bg-chrome-surface border border-chrome-strong overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between gap-3 px-5 h-12 border-b border-chrome shrink-0">
          <div className="flex items-center gap-2 shrink-0">
            <Layers className="w-4 h-4 text-accent" />
            <span className="text-[14px] font-semibold">{t('switcher.title')}</span>
            <span className="text-[11px] text-chrome-muted tabular-nums">
              ({filteredTabs.length}/{tabs.length})
            </span>
          </div>

          <div className="flex-1 max-w-xs flex items-center gap-1.5 h-8 px-2.5 rounded-xl bg-chrome-bg border border-chrome focus-within:border-accent">
            <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
            <input
              ref={searchInputRef}
              value={filterQuery}
              onChange={(e) => setFilterQuery(e.target.value)}
              placeholder={t('switcher.filterPlaceholder')}
              aria-label={t('switcher.filterPlaceholder')}
              className="w-full bg-transparent text-[12px] text-chrome outline-none placeholder:text-chrome-muted"
            />
            {filterQuery && (
              <button
                type="button"
                aria-label={t('common.clear')}
                onClick={() => setFilterQuery('')}
                className="p-0.5 rounded text-chrome-muted hover:text-chrome"
              >
                <X className="w-3 h-3" />
              </button>
            )}
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              onClick={async () => {
                try {
                  const count = await api.tabs.hibernateInactive();
                  showToast(
                    count > 0 ? `${count} ${t('tabs.hibernated')}` : t('eco.hibernateNow'),
                    'success'
                  );
                } catch {
                  showToast(t('common.actionFailed'), 'error');
                }
              }}
              className="hidden sm:inline-flex items-center gap-1.5 h-7 px-2.5 rounded-lg bg-chrome-bg border border-chrome hover:border-accent text-[11px] font-medium text-chrome-secondary hover:text-chrome transition-colors"
            >
              <Moon className="w-3 h-3 text-[var(--aether-warning-fg)]" />
              <span>{t('tabs.sleepIdle')}</span>
            </button>
            <button
              type="button"
              aria-label={t('common.close')}
              onClick={() => setVisualSwitcherOpen(false)}
              className="btn-ghost w-7 h-7"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Workspace & State Filter Pills */}
        <div className="flex items-center gap-1.5 px-5 py-2 border-b border-chrome bg-chrome-bg/50 overflow-x-auto no-scrollbar shrink-0">
          <button
            type="button"
            aria-pressed={scopeFilter === 'all'}
            onClick={() => setScopeFilter('all')}
            className={`px-2.5 py-1 rounded-full text-[11px] font-medium border shrink-0 transition-colors ${
              scopeFilter === 'all'
                ? 'bg-accent text-[var(--aether-accent-fg)] border-transparent font-semibold'
                : 'bg-chrome-surface border-chrome text-chrome-secondary hover:text-chrome'
            }`}
          >
            {t('switcher.allWorkspaces')} ({tabs.length})
          </button>

          {workspaces.map((ws) => {
            const count = tabs.filter((tab) => tab.workspaceId === ws.id).length;
            if (count === 0) return null;
            const hex = getGroupColorHex(ws.color);
            const active = scopeFilter === ws.id;
            return (
              <button
                key={ws.id}
                type="button"
                aria-pressed={active}
                onClick={() => setScopeFilter(ws.id)}
                className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full text-[11px] font-medium border shrink-0 transition-colors ${
                  active
                    ? 'bg-accent-soft border-accent text-accent font-semibold'
                    : 'bg-chrome-surface border-chrome text-chrome-secondary hover:text-chrome'
                }`}
              >
                <span className="w-2 h-2 rounded-full" style={{ backgroundColor: hex }} />
                <span>{getLocalizedWorkspaceName(ws, t)}</span>
                <span className="text-chrome-muted tabular-nums">{count}</span>
              </button>
            );
          })}

          <button
            type="button"
            aria-pressed={scopeFilter === 'audible'}
            onClick={() => setScopeFilter('audible')}
            className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-full text-[11px] font-medium border shrink-0 transition-colors ${
              scopeFilter === 'audible'
                ? 'bg-accent-soft border-accent text-accent font-semibold'
                : 'bg-chrome-surface border-chrome text-chrome-secondary hover:text-chrome'
            }`}
          >
            <Volume2 className="w-3 h-3 text-[var(--aether-success-fg)]" />
            <span>{t('switcher.audibleOnly')}</span>
          </button>

          <button
            type="button"
            aria-pressed={scopeFilter === 'sleeping'}
            onClick={() => setScopeFilter('sleeping')}
            className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-full text-[11px] font-medium border shrink-0 transition-colors ${
              scopeFilter === 'sleeping'
                ? 'bg-accent-soft border-accent text-accent font-semibold'
                : 'bg-chrome-surface border-chrome text-chrome-secondary hover:text-chrome'
            }`}
          >
            <Moon className="w-3 h-3 text-[var(--aether-warning-fg)]" />
            <span>{t('switcher.sleepingOnly')}</span>
          </button>
        </div>

        <div
          ref={gridRef}
          className="flex-1 overflow-y-auto p-4 grid grid-cols-1 sm:grid-cols-2 md:grid-cols-3 gap-3"
        >
          {filteredTabs.length === 0 ? (
            <div className="col-span-full py-12 text-center text-[13px] text-chrome-muted">
              {t('switcher.noMatches')}
            </div>
          ) : (
            filteredTabs.map((tab, idx) => {
              const ws = workspaces.find((w) => w.id === tab.workspaceId);
              const wsColor = ws ? getGroupColorHex(ws.color) : '#6366f1';
              const selected = idx === selectedIdx;
              const host = getHostname(tab.url);
              const memPct = Math.min(100, Math.max(4, Math.round((tab.memoryKB / (512 * 1024)) * 100)));

              return (
                <div
                  key={tab.id}
                  style={SWITCHER_CARD_CONTAINMENT}
                  onFocus={() => setSelectedIdx(idx)}
                  onMouseEnter={() => setSelectedIdx(idx)}
                  className={`relative surface-specular group flex flex-col justify-between p-3.5 rounded-2xl border overflow-hidden transition-[background-color,border-color,box-shadow] ${
                    selected
                      ? 'bg-accent-soft border-accent shadow-sm'
                      : 'bg-chrome-bg border-chrome hover:border-chrome-strong hover:bg-chrome-elevated/60'
                  } ${tab.isHibernated ? 'opacity-70' : ''}`}
                >
                  <span
                    aria-hidden="true"
                    className="absolute top-0 left-0 right-0 h-[2px]"
                    style={{ backgroundColor: wsColor }}
                  />

                  <button
                    ref={(el) => {
                      cardRefs.current[idx] = el;
                    }}
                    type="button"
                    tabIndex={selected ? 0 : -1}
                    onClick={() => void activateTabById(tab.id, tab.workspaceId)}
                    className="w-full text-left cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent rounded-lg"
                  >
                    <div className="flex items-start gap-2.5 pt-0.5">
                      <SwitcherCardIcon
                        url={tab.url}
                        title={tab.title}
                        favicon={tab.favicon}
                        wsColor={wsColor}
                      />
                      <div className="min-w-0 flex-1">
                        <div className="text-[13px] font-semibold truncate">
                          {tab.title || tab.url}
                        </div>
                        <div className="text-[11px] text-chrome-muted truncate">
                          {host || tab.url}
                        </div>
                      </div>
                      {tab.isPrivate && (
                        <span
                          title={t('tabs.privateBadge')}
                          className="inline-flex items-center px-1 py-0.5 rounded bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)] shrink-0"
                        >
                          <Shield className="w-3 h-3" />
                        </span>
                      )}
                      {tab.isAudible && !tab.isMuted && (
                        <Volume2 className="w-3.5 h-3.5 text-[var(--aether-success-fg)] shrink-0" />
                      )}
                      {tab.isMuted && (
                        <VolumeX className="w-3.5 h-3.5 text-[var(--aether-danger-fg)] shrink-0" />
                      )}
                      {tab.isHibernated && (
                        <Moon className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0" />
                      )}
                    </div>

                    <SwitcherCardThumbnail
                      thumbnailUrl={tab.thumbnailUrl}
                      title={tab.title || tab.url}
                    />

                    {/* Memory footprint micro-bar */}
                    <div className="mt-3 space-y-1.5">
                      <div className="h-1 w-full rounded-full bg-chrome-elevated overflow-hidden">
                        <div
                          className="h-full w-full rounded-full origin-left transition-transform duration-150"
                          style={{
                            transform: `scaleX(${(tab.isHibernated ? 4 : memPct) / 100})`,
                            backgroundColor: wsColor,
                            opacity: tab.isHibernated ? 0.35 : 0.85,
                          }}
                        />
                      </div>
                    </div>
                  </button>

                  <div className="flex items-center justify-between pt-1 mt-1.5 border-t border-chrome text-[10px] text-chrome-muted gap-1">
                    <div className="flex items-center gap-1.5 min-w-0">
                      <span className="w-2 h-2 rounded-full shrink-0" style={{ backgroundColor: wsColor }} />
                      <span className="truncate">{getLocalizedWorkspaceName(ws, t)}</span>
                      <span>·</span>
                      <span className="tabular-nums shrink-0">
                        {tab.isHibernated ? t('tabs.hibernated') : formatKB(tab.memoryKB)}
                      </span>
                    </div>

                    {selected && (
                      <div className="flex items-center gap-0.5 opacity-85 group-hover:opacity-100 group-focus-within:opacity-100 focus-within:opacity-100 shrink-0">
                        <button
                          type="button"
                          aria-label={tab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
                          title={tab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
                          onClick={(e) => {
                            e.stopPropagation();
                            void api.tabs
                              .toggleMute(tab.id)
                              .catch(() => showToast(t('common.actionFailed'), 'error'));
                          }}
                          className="p-1 rounded hover:bg-chrome-surface text-chrome-muted hover:text-chrome"
                        >
                          {tab.isMuted ? (
                            <VolumeX className="w-3 h-3 text-[var(--aether-danger-fg)]" />
                          ) : (
                            <Volume2 className="w-3 h-3" />
                          )}
                        </button>
                        <button
                          type="button"
                          aria-label={tab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
                          title={tab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
                          onClick={(e) => {
                            e.stopPropagation();
                            const op = tab.isHibernated
                              ? api.tabs.wake(tab.id)
                              : api.tabs.hibernate(tab.id);
                            void op.catch(() => showToast(t('common.actionFailed'), 'error'));
                          }}
                          className="p-1 rounded hover:bg-chrome-surface text-[var(--aether-warning-fg)]"
                        >
                          <Moon className="w-3 h-3" />
                        </button>
                        <button
                          type="button"
                          aria-label={t('tabs.openSplit')}
                          title={t('tabs.openSplit')}
                          onClick={async (e) => {
                            e.stopPropagation();
                            try {
                              await api.splitView.enable(undefined, tab.id);
                              setVisualSwitcherOpen(false);
                            } catch {
                              showToast(t('common.actionFailed'), 'error');
                            }
                          }}
                          className="p-1 rounded hover:bg-chrome-surface text-accent"
                        >
                          <Columns2 className="w-3 h-3" />
                        </button>
                        {!tab.isPinned && (
                          <button
                            type="button"
                            aria-label={t('tabs.closeTab')}
                            title={t('tabs.closeTab')}
                            onClick={(e) => {
                              e.stopPropagation();
                              void api.tabs
                                .close(tab.id)
                                .catch(() => showToast(t('common.actionFailed'), 'error'));
                            }}
                            className="p-1 rounded hover:bg-rose-500/20 text-[var(--aether-danger-fg)]"
                          >
                            <X className="w-3 h-3" />
                          </button>
                        )}
                      </div>
                    )}
                  </div>
                </div>
              );
            })
          )}
        </div>
      </div>
    </div>
  );

  return <FloatingLayerPortal>{modalNode}</FloatingLayerPortal>;
};
