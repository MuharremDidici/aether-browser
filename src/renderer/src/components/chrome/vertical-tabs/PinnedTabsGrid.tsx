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
      ? 'space-y-1'
      : `grid ${isNarrowWidth ? 'grid-cols-3 gap-1.5' : 'grid-cols-4 gap-1.5'}`;

    const getDropIndicator = (tabId: string): 'before' | 'after' | null => {
      if (!dragState || dragState.isDetaching || dragState.dropTarget?.targetTabId !== tabId) {
        return null;
      }
      return dragState.dropTarget.placeAfter ? 'after' : 'before';
    };

    return (
      <>
        {essentialsTabs.length > 0 && (
          <div
            data-section="essentials"
            className="space-y-1.5 pb-2 border-b border-[color-mix(in_srgb,var(--aether-border)_72%,transparent)]"
          >
            {!verticalTabsCollapsed && (
              <div className="flex items-center justify-between px-1">
                <span className="aether-sidebar-eyebrow">{t('spaces.essentials')}</span>
                <span className="font-mono text-[11px] tabular-nums text-chrome-muted">
                  {essentialsTabs.length}
                </span>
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
          <div
            data-section="workspace-pinned"
            className="space-y-1.5 pb-2 border-b border-[color-mix(in_srgb,var(--aether-border)_72%,transparent)]"
          >
            {!verticalTabsCollapsed && essentialsAndTodayEnabled && (
              <div className="flex items-center justify-between px-1">
                <span className="aether-sidebar-eyebrow">{t('spaces.pinned')}</span>
                <span className="font-mono text-[11px] tabular-nums text-chrome-muted">
                  {pinnedTabs.length}
                </span>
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
