import React from 'react';
import { ArrowLeftRight, SplitSquareHorizontal, X } from 'lucide-react';
import type { SplitViewState, Tab } from '@shared/types';
import { useApi, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { getDisplayTabTitle } from '../../../utils/format';
import { isSplitViewShowingForTab } from '../../../utils/splitView';
import { SiteFavicon } from '../SiteFavicon';
import type { PairedSplitTabs } from './useVerticalTabListState';

interface VerticalPairedSplitCardProps {
  pairedSplitTabs: PairedSplitTabs | null;
  splitView: SplitViewState;
  activeTabId: string | null;
  focusableTabId: string | null;
  isNarrowWidth: boolean;
  ecoReducedMotion: boolean;
  onActivateTab: (tabId: string) => void;
  onContextMenuTab: (e: React.MouseEvent, tabId: string) => void;
  onHoverStart: (tab: Tab, rect: DOMRect) => void;
  onHoverEnd: (tabId: string) => void;
}

export const VerticalPairedSplitCard: React.FC<VerticalPairedSplitCardProps> = React.memo(
  ({
    pairedSplitTabs,
    splitView,
    activeTabId,
    focusableTabId,
    isNarrowWidth,
    ecoReducedMotion,
    onActivateTab,
    onContextMenuTab,
    onHoverStart,
    onHoverEnd,
  }) => {
    const api = useApi();
    const { showToast } = useToast();
    const { t } = useI18n();

    if (!pairedSplitTabs) return null;
    const { leftTab, rightTab } = pairedSplitTabs;
    const isSplitShowing = isSplitViewShowingForTab(splitView, activeTabId);

    return (
      <div className="aether-split-card rounded-ae-xl p-1.5 space-y-1">
        <div className="flex items-center justify-between gap-1 px-1 pb-0.5 text-micro">
          <span className="inline-flex items-center gap-1.5 font-semibold text-chrome min-w-0">
            <SplitSquareHorizontal
              className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0"
              strokeWidth={1.75}
            />
            <span className="truncate">{t('shell.pairedSplitTitle')}</span>
          </span>
          <div className="flex items-center gap-0.5 shrink-0">
            {isNarrowWidth ? (
              <span
                title={isSplitShowing ? t('shell.pairedSplitActive') : t('split.pairedPaused')}
                className={`w-2 h-2 rounded-full mx-0.5 shrink-0 ${
                  isSplitShowing ? 'bg-[var(--aether-tonal-teal)]' : 'bg-chrome-muted'
                }`}
              >
                <span className="sr-only">
                  {isSplitShowing ? t('shell.pairedSplitActive') : t('split.pairedPaused')}
                </span>
              </span>
            ) : (
              <span
                className={`px-1.5 py-0.5 rounded-ae-md text-micro font-semibold leading-none tabular-nums shrink-0 ${
                  isSplitShowing
                    ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                    : 'bg-[var(--aether-tonal-surface-high)] text-chrome-muted'
                }`}
              >
                {isSplitShowing ? t('shell.pairedSplitActive') : t('split.pairedPaused')}
              </span>
            )}
            <button
              type="button"
              aria-label={t('split.swap')}
              title={t('split.swap')}
              onClick={() =>
                void api.splitView
                  .swap()
                  .catch(() => showToast(t('common.actionFailed'), 'error'))
              }
              className="btn-ghost w-6 h-6 min-w-6 min-h-6 rounded-ae-md text-chrome-muted hover:text-chrome shrink-0 active:scale-[0.92] transition-[background-color,color,transform]"
            >
              <ArrowLeftRight className="w-3 h-3" strokeWidth={1.75} />
            </button>
            <button
              type="button"
              aria-label={t('split.exit')}
              title={t('split.exit')}
              onClick={() =>
                void api.splitView
                  .disable()
                  .catch(() => showToast(t('common.actionFailed'), 'error'))
              }
              className="btn-ghost w-6 h-6 min-w-6 min-h-6 rounded-ae-md text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)] shrink-0 active:scale-[0.92] transition-[background-color,color,transform]"
            >
              <X className="w-3 h-3" strokeWidth={1.75} />
            </button>
          </div>
        </div>

        <div className="space-y-0.5">
          {[leftTab, rightTab].map((paneTab, idx) => {
            const isPaneActive = paneTab.id === activeTabId;
            const displayTitle = getDisplayTabTitle(paneTab, t);
            return (
              <React.Fragment key={paneTab.id}>
                {idx === 1 && (
                  <div
                    aria-hidden="true"
                    className="mx-2 h-px bg-[color-mix(in_srgb,var(--aether-border)_65%,transparent)]"
                  />
                )}
                <button
                  type="button"
                  role="tab"
                  aria-selected={isPaneActive}
                  aria-label={displayTitle}
                  title={displayTitle}
                  tabIndex={paneTab.id === focusableTabId ? 0 : -1}
                  data-split-pane={idx === 0 ? 'left' : 'right'}
                  onClick={() => onActivateTab(paneTab.id)}
                  onContextMenu={(e) => onContextMenuTab(e, paneTab.id)}
                  onMouseEnter={(e) =>
                    onHoverStart(paneTab, e.currentTarget.getBoundingClientRect())
                  }
                  onMouseLeave={() => onHoverEnd(paneTab.id)}
                  className={`relative flex items-center gap-2 min-w-0 w-full h-8 rounded-ae-lg border text-caption leading-[1.3] text-start transition-[background-color,border-color,color,transform] active:scale-[0.985] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-inset ${
                    isNarrowWidth ? 'ps-3 pe-1.5' : 'ps-3 pe-2'
                  } ${
                    isPaneActive
                      ? 'bg-[var(--aether-tonal-surface-lowest)] border-[color-mix(in_srgb,var(--aether-accent)_52%,transparent)] text-chrome font-semibold shadow-ae-rest'
                      : 'bg-[color-mix(in_srgb,var(--aether-tonal-surface)_42%,transparent)] border-transparent text-chrome-secondary font-medium hover:bg-[color-mix(in_srgb,var(--aether-tonal-surface-lowest)_58%,transparent)] hover:text-chrome'
                  }`}
                >
                  {isPaneActive && (
                    <span
                      aria-hidden="true"
                      className="absolute start-1.5 top-2 bottom-2 w-[2.5px] rounded-full bg-accent"
                    />
                  )}
                  <SiteFavicon
                    src={paneTab.favicon}
                    url={paneTab.url}
                    title={displayTitle}
                    size="sm"
                    framed
                    isLoading={paneTab.isLoading}
                    isHibernated={paneTab.isHibernated}
                    reducedMotion={ecoReducedMotion}
                  />
                  <span className="truncate flex-1">{displayTitle}</span>
                </button>
              </React.Fragment>
            );
          })}
        </div>
      </div>
    );
  }
);
VerticalPairedSplitCard.displayName = 'VerticalPairedSplitCard';
