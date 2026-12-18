import React, { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import { ArrowLeftRight, Bot, Check, ChevronDown, Columns2, Search, X } from 'lucide-react';
import { getEligibleSplitPaneTabs, isSplitViewShowing } from '@shared/splitView';
import type { Tab } from '@shared/types';
import { useApi, useOverlayCore, useTabsCore, useToast } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { getDisplayTabTitle, getHostname, isInternalUrl } from '../utils/format';
import { setPrivatePendingAiPrompt } from '../utils/pendingAiPrompt';
import { AnchoredPopover } from './AnchoredPopover';
import { SiteFavicon } from './chrome/SiteFavicon';

type SplitPane = 'left' | 'right';

function getTabSubtitle(url: string): string {
  if (!url) return '';
  if (isInternalUrl(url)) return url;
  const host = getHostname(url);
  try {
    const parsed = new URL(url);
    if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
      const path = parsed.pathname && parsed.pathname !== '/' ? parsed.pathname : '';
      const display = `${host}${path}`;
      return display || url;
    }
  } catch {
    // Fall back to hostname/raw URL below
  }
  return host || url;
}

export const SplitViewBar: React.FC = React.memo(() => {
  const api = useApi();
  const { splitView, tabs, activeTab, activeWorkspaceId } = useTabsCore();
  const { setSidebarPanel } = useOverlayCore();
  const { showToast } = useToast();
  const { t } = useI18n();

  const leftTriggerRef = useRef<HTMLButtonElement>(null);
  const rightTriggerRef = useRef<HTMLButtonElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const optionRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const listboxId = useId();

  const [openPane, setOpenPane] = useState<SplitPane | null>(null);
  const [query, setQuery] = useState('');
  const [highlightedIndex, setHighlightedIndex] = useState(0);

  const isSplitShowing = isSplitViewShowing(splitView, activeTab?.id ?? null);

  useEffect(() => {
    return api.on.dismissOverlays(() => {
      setOpenPane(null);
    });
  }, [api]);

  useEffect(() => {
    if (!isSplitShowing && openPane !== null) {
      setOpenPane(null);
    }
  }, [isSplitShowing, openPane]);

  const eligibleTabs = useMemo(
    () =>
      isSplitShowing
        ? getEligibleSplitPaneTabs(tabs, splitView, activeWorkspaceId)
        : [],
    [isSplitShowing, tabs, splitView, activeWorkspaceId]
  );

  const filteredTabs = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return eligibleTabs;
    return eligibleTabs.filter((tab) => {
      const displayTitle = getDisplayTabTitle(tab, t).toLowerCase();
      return (
        displayTitle.includes(q) ||
        tab.title.toLowerCase().includes(q) ||
        tab.url.toLowerCase().includes(q)
      );
    });
  }, [eligibleTabs, query, t]);

  const safeHighlightedIndex =
    filteredTabs.length === 0 ? -1 : Math.min(highlightedIndex, filteredTabs.length - 1);

  useEffect(() => {
    if (openPane === null || safeHighlightedIndex < 0) return;
    optionRefs.current[safeHighlightedIndex]?.scrollIntoView?.({ block: 'nearest' });
  }, [openPane, safeHighlightedIndex]);

  const closePopover = useCallback(
    (restoreFocus = false) => {
      const triggerEl =
        openPane === 'left'
          ? leftTriggerRef.current
          : openPane === 'right'
            ? rightTriggerRef.current
            : null;
      setOpenPane(null);
      setQuery('');
      if (restoreFocus && triggerEl?.isConnected) {
        triggerEl.focus();
      }
    },
    [openPane]
  );

  const togglePanePicker = useCallback(
    (pane: SplitPane) => {
      if (openPane === pane) {
        closePopover(false);
        return;
      }
      const targetTabId = pane === 'left' ? splitView.leftTabId : splitView.rightTabId;
      const currentIdx = eligibleTabs.findIndex((tab) => tab.id === targetTabId);
      setQuery('');
      setHighlightedIndex(currentIdx >= 0 ? currentIdx : 0);
      setOpenPane(pane);
    },
    [openPane, closePopover, splitView.leftTabId, splitView.rightTabId, eligibleTabs]
  );

  const handleSelectTab = useCallback(
    (pane: SplitPane, tab: Tab) => {
      setOpenPane(null);
      setQuery('');
      void api.splitView
        .setPaneTab(pane, tab.id)
        .catch(() => showToast(t('common.actionFailed'), 'error'));
    },
    [api, showToast, t]
  );

  if (!isSplitShowing) return null;

  const leftTab = tabs.find((tab) => tab.id === splitView.leftTabId);
  const rightTab = tabs.find((tab) => tab.id === splitView.rightTabId);
  const leftTitle = leftTab ? getDisplayTabTitle(leftTab, t) : '—';
  const rightTitle = rightTab ? getDisplayTabTitle(rightTab, t) : '—';

  const handleSynthesizeSplit = () => {
    const prompt = t('split.synthesizePrompt', {
      leftTitle,
      leftUrl: leftTab?.url ?? '',
      rightTitle,
      rightUrl: rightTab?.url ?? '',
    });
    setPrivatePendingAiPrompt(prompt, activeTab?.id ?? null);
    setSidebarPanel('ai');
  };

  const activePaneTitle =
    openPane === 'right' ? t('split.selectRightTab') : t('split.selectLeftTab');
  const activeOptionId =
    openPane !== null && safeHighlightedIndex >= 0
      ? `${listboxId}-option-${safeHighlightedIndex}`
      : undefined;

  const handleSearchKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.nativeEvent.isComposing || e.keyCode === 229) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      closePopover(true);
      return;
    }
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (filteredTabs.length === 0) return;
      setHighlightedIndex((idx) => (idx + 1) % filteredTabs.length);
      return;
    }
    if (e.key === 'ArrowUp') {
      e.preventDefault();
      if (filteredTabs.length === 0) return;
      setHighlightedIndex((idx) => (idx - 1 + filteredTabs.length) % filteredTabs.length);
      return;
    }
    if (e.key === 'Home') {
      e.preventDefault();
      if (filteredTabs.length === 0) return;
      setHighlightedIndex(0);
      return;
    }
    if (e.key === 'End') {
      e.preventDefault();
      if (filteredTabs.length === 0) return;
      setHighlightedIndex(filteredTabs.length - 1);
      return;
    }
    if (e.key === 'Enter' && openPane !== null) {
      e.preventDefault();
      const target = filteredTabs[safeHighlightedIndex];
      if (target) {
        handleSelectTab(openPane, target);
      }
    }
  };

  return (
    <div className="px-2 pt-1 shrink-0">
      <div className="flex flex-wrap sm:flex-nowrap items-center justify-between gap-x-2 gap-y-1 min-h-8 py-1 px-2.5 rounded-full bg-[var(--aether-tonal-surface)] border border-chrome text-[11.5px] surface-specular overflow-hidden">
        <div className="flex items-center gap-1.5 flex-1 min-w-0">
          <span className="inline-flex items-center justify-center w-5 h-5 rounded-full bg-accent-soft text-accent shrink-0">
            <Columns2 className="w-3 h-3" />
          </span>
          <button
            ref={leftTriggerRef}
            type="button"
            aria-haspopup="listbox"
            aria-expanded={openPane === 'left'}
            aria-controls={openPane === 'left' ? listboxId : undefined}
            onClick={() => togglePanePicker('left')}
            title={`${t('split.leftPane')}: ${leftTitle}`}
            className={`min-w-0 flex-1 max-w-[220px] px-2.5 py-0.5 rounded-full border transition-colors text-left inline-flex items-center gap-1.5 ${
              splitView.activePane === 'left'
                ? 'bg-[var(--aether-tonal-surface-lowest)] border-accent text-chrome font-semibold shadow-sm'
                : 'bg-transparent border-chrome text-chrome-secondary hover:bg-chrome-hover hover:text-chrome'
            }`}
          >
            <span
              className="w-2 h-2 rounded-full bg-[var(--aether-tonal-teal)] shrink-0"
              aria-hidden="true"
            />
            <span className="truncate flex-1 min-w-0">
              {t('split.left')}: {leftTitle}
            </span>
            <ChevronDown
              className={`w-3 h-3 shrink-0 transition-transform ${
                openPane === 'left' ? 'rotate-180' : ''
              }`}
              aria-hidden="true"
            />
          </button>
          <button
            type="button"
            onClick={() => api.splitView.swap()}
            aria-label={t('split.swap')}
            title={t('split.swap')}
            className="btn-ghost w-6 h-6 text-chrome-secondary hover:text-chrome shrink-0"
          >
            <ArrowLeftRight className="w-3.5 h-3.5" />
          </button>
          <button
            ref={rightTriggerRef}
            type="button"
            aria-haspopup="listbox"
            aria-expanded={openPane === 'right'}
            aria-controls={openPane === 'right' ? listboxId : undefined}
            onClick={() => togglePanePicker('right')}
            title={`${t('split.rightPane')}: ${rightTitle}`}
            className={`min-w-0 flex-1 max-w-[220px] px-2.5 py-0.5 rounded-full border transition-colors text-left inline-flex items-center gap-1.5 ${
              splitView.activePane === 'right'
                ? 'bg-[var(--aether-tonal-surface-lowest)] border-accent text-chrome font-semibold shadow-sm'
                : 'bg-transparent border-chrome text-chrome-secondary hover:bg-chrome-hover hover:text-chrome'
            }`}
          >
            <span
              className="w-2 h-2 rounded-full bg-[var(--aether-tonal-indigo)] shrink-0"
              aria-hidden="true"
            />
            <span className="truncate flex-1 min-w-0">
              {t('split.right')}: {rightTitle}
            </span>
            <ChevronDown
              className={`w-3 h-3 shrink-0 transition-transform ${
                openPane === 'right' ? 'rotate-180' : ''
              }`}
              aria-hidden="true"
            />
          </button>
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            onClick={handleSynthesizeSplit}
            title={t('palette.aiSynthesizeSplit')}
            className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] hover:opacity-90 text-[11px] font-semibold transition-opacity shrink-0"
          >
            <Bot className="w-3 h-3" />
            <span className="hidden md:inline">{t('split.synthesize')}</span>
          </button>

          <span className="hidden lg:inline text-[11px] text-chrome-muted mr-0.5">
            {t('split.ratio')}
          </span>
          <div className="inline-flex items-center rounded-full bg-[var(--aether-tonal-surface-lowest)] border border-chrome p-0.5">
            {[0.35, 0.5, 0.65].map((r) => (
              <button
                key={r}
                type="button"
                aria-pressed={Math.abs(splitView.ratio - r) < 0.05}
                onClick={() => api.splitView.setRatio(r)}
                className={`px-1.5 sm:px-2 py-0.5 rounded-full text-[11px] tabular-nums transition-colors ${
                  Math.abs(splitView.ratio - r) < 0.05
                    ? 'bg-accent-soft text-accent font-semibold'
                    : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
                }`}
              >
                {Math.round(r * 100)}/{Math.round((1 - r) * 100)}
              </button>
            ))}
          </div>
          <button
            type="button"
            aria-label={t('split.exit')}
            title={t('split.exit')}
            onClick={() => api.splitView.disable()}
            className="inline-flex items-center gap-1 px-2 py-1 rounded-full hover:bg-[var(--aether-danger-bg)] text-chrome-secondary hover:text-[var(--aether-danger-fg)] transition-colors"
          >
            <X className="w-3.5 h-3.5" />
            <span className="hidden sm:inline font-medium">{t('split.exit')}</span>
          </button>
        </div>
      </div>

      <AnchoredPopover
        isOpen={openPane !== null}
        onClose={() => closePopover(true)}
        ariaLabel={activePaneTitle}
        anchorRef={openPane === 'right' ? rightTriggerRef : leftTriggerRef}
        align="start"
        side="bottom"
        offset={6}
        widthClassName="w-[320px] max-w-[calc(100vw-16px)]"
        initialFocusRef={searchInputRef}
        closeLabel={t('common.close')}
        icon={
          <span
            aria-hidden="true"
            className={`w-2.5 h-2.5 rounded-full shrink-0 ${
              openPane === 'right'
                ? 'bg-[var(--aether-tonal-indigo)]'
                : 'bg-[var(--aether-tonal-teal)]'
            }`}
          />
        }
        title={activePaneTitle}
        headerExtra={
          <span className="px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-surface-high)] text-[10.5px] font-mono tabular-nums text-chrome-muted">
            {filteredTabs.length}
          </span>
        }
        bodyClassName="flex flex-col flex-1 min-h-0 overflow-hidden"
      >
        <div className="p-2 border-b border-[var(--aether-border)]/60 shrink-0">
          <div className="flex items-center gap-1.5 h-8 px-2.5 rounded-xl bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-chrome focus-within:border-accent focus-within:ring-2 focus-within:ring-[var(--aether-accent-ring)]">
            <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" aria-hidden="true" />
            <input
              ref={searchInputRef}
              type="text"
              role="combobox"
              aria-expanded={openPane !== null}
              aria-controls={listboxId}
              aria-activedescendant={activeOptionId}
              aria-autocomplete="list"
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
                setHighlightedIndex(0);
              }}
              onKeyDown={handleSearchKeyDown}
              placeholder={t('split.searchTabsPlaceholder')}
              aria-label={t('split.searchTabsPlaceholder')}
              className="w-full min-w-0 bg-transparent text-[12px] text-chrome outline-none placeholder:text-chrome-muted"
            />
          </div>
        </div>

        <div
          id={listboxId}
          role="listbox"
          aria-label={activePaneTitle}
          className="flex-1 min-h-0 overflow-y-auto p-1.5 space-y-0.5 max-h-[280px]"
        >
          {filteredTabs.length === 0 ? (
            <div className="px-3 py-6 text-center text-[12px] text-chrome-muted">
              {t('split.noMatchingTabs')}
            </div>
          ) : (
            filteredTabs.map((tab, idx) => {
              const targetTabId =
                openPane === 'left' ? splitView.leftTabId : splitView.rightTabId;
              const oppositeTabId =
                openPane === 'left' ? splitView.rightTabId : splitView.leftTabId;
              const isCurrentInTargetPane = tab.id === targetTabId;
              const isInOppositePane = tab.id === oppositeTabId;
              const isHighlighted = idx === safeHighlightedIndex;
              const title = getDisplayTabTitle(tab, t);
              const subtitle = getTabSubtitle(tab.url);

              return (
                <button
                  key={tab.id}
                  id={`${listboxId}-option-${idx}`}
                  ref={(el) => {
                    optionRefs.current[idx] = el;
                  }}
                  type="button"
                  role="option"
                  aria-selected={isCurrentInTargetPane}
                  onMouseEnter={() => setHighlightedIndex(idx)}
                  onClick={() => {
                    if (openPane !== null) handleSelectTab(openPane, tab);
                  }}
                  className={`w-full flex items-center gap-2.5 px-2.5 py-2 rounded-xl text-left transition-colors ${
                    isHighlighted
                      ? 'bg-[var(--aether-tonal-surface-high)] text-chrome'
                      : 'text-chrome-secondary hover:bg-chrome-hover hover:text-chrome'
                  }`}
                >
                  <SiteFavicon
                    src={tab.favicon}
                    className="w-4 h-4 rounded-sm object-contain shrink-0"
                  />
                  <div className="flex-1 min-w-0">
                    <div className="text-[12px] font-medium text-chrome truncate">{title}</div>
                    {subtitle && (
                      <div className="text-[10.5px] text-chrome-muted truncate">{subtitle}</div>
                    )}
                  </div>
                  {isCurrentInTargetPane ? (
                    <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[10.5px] font-semibold shrink-0">
                      <Check className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
                      <span>{t('split.currentPaneBadge')}</span>
                    </span>
                  ) : isInOppositePane ? (
                    <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-surface-lowest)] border border-chrome text-chrome-secondary text-[10.5px] font-medium shrink-0">
                      <ArrowLeftRight className="w-3 h-3 shrink-0" aria-hidden="true" />
                      <span>{t('split.swapWithOtherPane')}</span>
                    </span>
                  ) : tab.isHibernated ? (
                    <span className="px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-surface-lowest)] text-chrome-muted text-[10.5px] font-medium shrink-0">
                      {t('tabsBoard.sleepingLabel')}
                    </span>
                  ) : null}
                </button>
              );
            })
          )}
        </div>
      </AnchoredPopover>
    </div>
  );
});

SplitViewBar.displayName = 'SplitViewBar';
