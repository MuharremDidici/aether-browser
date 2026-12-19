import React from 'react';
import type { Tab } from '@shared/types';
import { getTabDragTransformStyle } from '../../../hooks/useTabDrag';
import { useI18n } from '../../../i18n';
import type { VerticalTabRowSharedProps } from './types';
import { VerticalTabRow } from './VerticalTabRow';

interface PinnedTabsGridProps {
  essentialsTabs: Tab[];
  pinnedTabs: Tab[];
  pinnedIds: string[];
  isNarrowWidth: boolean;
  essentialsAndTodayEnabled: boolean;
  shared: VerticalTabRowSharedProps;
}

export const PinnedTabsGrid: React.FC<PinnedTabsGridProps> = React.memo(
  ({
    essentialsTabs,
    pinnedTabs,
    pinnedIds,
    isNarrowWidth,
    essentialsAndTodayEnabled,
    shared,
  }) => {
    const { t } = useI18n();
    const { verticalTabsCollapsed, dragState, isUnifiedStrip } = shared;
    const gridClass = verticalTabsCollapsed
      ? 'space-y-1.5'
      : `grid grid-cols-4 ${isNarrowWidth ? 'gap-1' : 'gap-1.5'}`;

    const getDropIndicator = (tabId: string): 'before' | 'after' | null => {
      if (!dragState || dragState.isDetaching || dragState.dropTarget?.targetTabId !== tabId) {
        return null;
      }
      return dragState.dropTarget.placeAfter ? 'after' : 'before';
    };

    return (
      <>
        {essentialsTabs.length > 0 && (
          <div data-section="essentials" className="space-y-1 pb-2 border-b border-chrome">
            {!verticalTabsCollapsed && (
              <div className="px-1.5 text-[11px] font-semibold tracking-wider text-chrome-muted uppercase">
                {t('spaces.essentials')}
              </div>
            )}
            <div className={gridClass}>
              {essentialsTabs.map((tab) => (
                <VerticalTabRow
                  key={tab.id}
                  tab={tab}
                  shared={shared}
                  favoriteTile={!verticalTabsCollapsed}
                  dragStyle={getTabDragTransformStyle(
                    dragState,
                    tab.id,
                    true,
                    'vertical',
                    pinnedIds
                  )}
                  dropIndicator={getDropIndicator(tab.id)}
                />
              ))}
            </div>
          </div>
        )}

        {pinnedTabs.length > 0 && (
          <div data-section="workspace-pinned" className="space-y-1 pb-2 border-b border-chrome">
            {!verticalTabsCollapsed && essentialsAndTodayEnabled && (
              <div className="px-1.5 text-[11px] font-semibold tracking-wider text-chrome-muted uppercase">
                {t('spaces.pinned')}
              </div>
            )}
            <div className={gridClass}>
              {pinnedTabs.map((tab) => (
                <VerticalTabRow
                  key={tab.id}
                  tab={tab}
                  shared={shared}
                  favoriteTile={!verticalTabsCollapsed}
                  unifiedMode={isUnifiedStrip}
                  dragStyle={getTabDragTransformStyle(
                    dragState,
                    tab.id,
                    true,
                    'vertical',
                    pinnedIds
                  )}
                  dropIndicator={getDropIndicator(tab.id)}
                />
              ))}
            </div>
          </div>
        )}
      </>
    );
  }
);
PinnedTabsGrid.displayName = 'PinnedTabsGrid';
