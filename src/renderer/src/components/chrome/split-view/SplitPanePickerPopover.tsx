import React from 'react';
import { ArrowLeftRight, Check, Columns2, Plus, Search } from 'lucide-react';
import type { Tab, Workspace } from '@shared/types';
import { getDisplayTabTitle, getHostname, isInternalUrl } from '../../../utils/format';
import { getGroupColorVar, normalizeHexColor } from '../../../utils/theme';
import { AnchoredPopover, type AnchorRectLike } from '../../AnchoredPopover';
import { SiteFavicon } from '../SiteFavicon';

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

export interface SplitPanePickerPopoverProps {
  pickerPaneIndex: number | null;
  pickerAnchorRect: AnchorRectLike | null;
  pickerCurrentTab: Tab | undefined;
  listboxId: string;
  query: string;
  onChangeQuery: (value: string) => void;
  filteredTabs: Tab[];
  safeHighlightedIndex: number;
  onHighlightIndex: (idx: number) => void;
  paneAssignedIndexByTabId: Map<string, number>;
  workspaceById: Map<string, Workspace>;
  searchInputRef: React.RefObject<HTMLInputElement | null>;
  optionRefs: React.MutableRefObject<Array<HTMLButtonElement | null>>;
  onSearchKeyDown: (e: React.KeyboardEvent<HTMLInputElement>) => void;
  onAssignTab: (paneIndex: number, tabId: string) => void;
  onCreateTabInPane: (paneIndex: number) => void;
  onClose: (restoreFocus: boolean) => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const SplitPanePickerPopover: React.FC<SplitPanePickerPopoverProps> = ({
  pickerPaneIndex,
  pickerAnchorRect,
  pickerCurrentTab,
  listboxId,
  query,
  onChangeQuery,
  filteredTabs,
  safeHighlightedIndex,
  onHighlightIndex,
  paneAssignedIndexByTabId,
  workspaceById,
  searchInputRef,
  optionRefs,
  onSearchKeyDown,
  onAssignTab,
  onCreateTabInPane,
  onClose,
  t,
}) => {
  const activeOptionId =
    pickerPaneIndex !== null && safeHighlightedIndex >= 0
      ? `${listboxId}-option-${safeHighlightedIndex}`
      : undefined;

  return (
    <AnchoredPopover
      isOpen={pickerPaneIndex !== null}
      onClose={() => onClose(true)}
      ariaLabel={t('split.selectTabForPane')}
      anchorRect={pickerAnchorRect}
      align="start"
      side="bottom"
      offset={6}
      size="sm"
      initialFocusRef={searchInputRef}
      closeLabel={t('common.close')}
      title={t('split.selectTabForPane')}
      subtitle={pickerCurrentTab ? getDisplayTabTitle(pickerCurrentTab, t) : undefined}
      icon={<Columns2 className="w-4 h-4 text-accent" strokeWidth={1.75} />}
      headerExtra={
        <span className="px-1.5 py-0.5 rounded-full bg-tonal-surface-high text-micro font-mono tabular-nums text-chrome-muted">
          {filteredTabs.length}
        </span>
      }
      bodyClassName="flex flex-col flex-1 min-h-0 overflow-hidden"
      footer={
        pickerPaneIndex !== null ? (
          <button
            type="button"
            onClick={() => onCreateTabInPane(pickerPaneIndex)}
            className="w-full flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-ae-md bg-accent-soft text-accent text-caption font-semibold hover:opacity-90"
          >
            <Plus className="w-3.5 h-3.5" strokeWidth={1.75} />
            <span>{t('split.newTabInPane')}</span>
          </button>
        ) : null
      }
    >
      <div className="p-2 border-b border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)] shrink-0">
        <div className="flex items-center gap-1.5 h-8 px-2.5 rounded-ae-xl bg-tonal-tile border border-chrome focus-within:border-accent focus-within:ring-2 focus-within:ring-[var(--aether-accent-ring)]">
          <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" strokeWidth={1.75} aria-hidden="true" />
          <input
            ref={searchInputRef}
            type="text"
            role="combobox"
            aria-expanded={pickerPaneIndex !== null}
            aria-controls={listboxId}
            aria-activedescendant={activeOptionId}
            aria-autocomplete="list"
            value={query}
            onChange={(e) => {
              onChangeQuery(e.target.value);
              onHighlightIndex(0);
            }}
            onKeyDown={onSearchKeyDown}
            placeholder={t('split.searchTabsPlaceholder')}
            aria-label={t('split.searchTabsPlaceholder')}
            className="w-full min-w-0 bg-transparent text-caption text-chrome focus-visible:outline-none placeholder:text-chrome-muted"
          />
        </div>
      </div>

      <div
        id={listboxId}
        role="listbox"
        aria-label={t('split.selectTabForPane')}
        className="flex-1 min-h-0 overflow-y-auto p-1.5 space-y-0.5 max-h-[280px]"
      >
        {filteredTabs.length === 0 ? (
          <div className="px-3 py-6 text-center text-caption text-chrome-muted">
            {t('split.noMatchingTabs')}
          </div>
        ) : (
          pickerPaneIndex !== null &&
          filteredTabs.map((candidate, idx) => {
            const assignedPaneIdx = paneAssignedIndexByTabId.get(candidate.id);
            const isCurrentPaneTab = assignedPaneIdx === pickerPaneIndex;
            const isOtherPaneTab =
              assignedPaneIdx !== undefined && assignedPaneIdx !== pickerPaneIndex;
            const isHighlighted = idx === safeHighlightedIndex;
            const ws = workspaceById.get(candidate.workspaceId);
            const wsColor = ws
              ? normalizeHexColor(ws.accentOverride) ?? getGroupColorVar(ws.color)
              : 'var(--aether-tonal-indigo)';
            const title = getDisplayTabTitle(candidate, t);
            const subtitle = getTabSubtitle(candidate.url);

            return (
              <button
                key={candidate.id}
                id={`${listboxId}-option-${idx}`}
                ref={(el) => {
                  optionRefs.current[idx] = el;
                }}
                type="button"
                role="option"
                aria-selected={isCurrentPaneTab}
                disabled={isCurrentPaneTab}
                onMouseEnter={() => onHighlightIndex(idx)}
                onClick={() => {
                  if (!isCurrentPaneTab) {
                    onAssignTab(pickerPaneIndex, candidate.id);
                  }
                }}
                className={`w-full flex items-center justify-between gap-2 px-2.5 py-2 rounded-ae-xl text-start transition-colors ${
                  isCurrentPaneTab
                    ? 'bg-accent-soft text-accent font-semibold'
                    : isHighlighted
                      ? 'bg-tonal-surface-high text-chrome'
                      : 'text-chrome-secondary hover:bg-chrome-hover hover:text-chrome'
                }`}
              >
                <div className="flex items-center gap-2 min-w-0 flex-1">
                  <span
                    className="w-2 h-2 rounded-full shrink-0"
                    style={{ backgroundColor: wsColor }}
                    aria-hidden="true"
                  />
                  <SiteFavicon
                    src={candidate.favicon}
                    url={candidate.url}
                    title={title}
                    className="w-4 h-4 rounded-ae-sm object-contain shrink-0"
                  />
                  <div className="min-w-0 flex-1">
                    <div className="text-caption font-medium text-chrome truncate">{title}</div>
                    {subtitle && (
                      <div className="text-micro text-chrome-muted truncate font-mono">
                        {subtitle}
                      </div>
                    )}
                  </div>
                </div>
                {isCurrentPaneTab ? (
                  <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full bg-tonal-teal-soft text-tonal-on-teal-soft text-micro font-semibold shrink-0">
                    <Check className="w-3.5 h-3.5 shrink-0" strokeWidth={1.75} aria-hidden="true" />
                    <span>{t('split.currentPaneBadge')}</span>
                  </span>
                ) : isOtherPaneTab ? (
                  <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full bg-tonal-surface-lowest border border-chrome text-chrome-secondary text-micro font-medium shrink-0">
                    <ArrowLeftRight className="w-3 h-3 shrink-0" strokeWidth={1.75} aria-hidden="true" />
                    <span>{t('split.swapWithOtherPane')}</span>
                  </span>
                ) : candidate.isHibernated ? (
                  <span className="px-1.5 py-0.5 rounded-full bg-tonal-surface-lowest text-chrome-muted text-micro font-medium shrink-0">
                    {t('tabsBoard.sleepingLabel')}
                  </span>
                ) : null}
              </button>
            );
          })
        )}
      </div>
    </AnchoredPopover>
  );
};
