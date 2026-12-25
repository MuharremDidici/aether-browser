import React from 'react';
import type { Tab } from '@shared/types';
import { getSplitPaneTabIds } from '../../../utils/splitView';
import { TabItem } from '../../TabItem';
import type { VerticalTabRowSharedProps } from './types';

interface VerticalTabRowProps {
  tab: Tab;
  shared: VerticalTabRowSharedProps;
  favoriteTile?: boolean;
  groupColorHex?: string;
  islandColorHex?: string;
  unifiedMode?: boolean;
  inGroupContainer?: boolean;
  dragStyle?: React.CSSProperties;
  dropIndicator: 'before' | 'after' | null;
}

export const VerticalTabRow: React.FC<VerticalTabRowProps> = React.memo(
  ({
    tab,
    shared,
    favoriteTile,
    groupColorHex,
    islandColorHex,
    unifiedMode,
    inGroupContainer,
    dragStyle,
    dropIndicator,
  }) => {
    const { splitView, dragState } = shared;
    return (
      <TabItem
        tab={tab}
        isActive={tab.id === shared.activeTabId}
        isSelected={shared.selectedSet.has(tab.id)}
        tabIndex={tab.id === shared.focusableTabId ? 0 : -1}
        isInSplit={
          splitView.enabled && getSplitPaneTabIds(splitView).includes(tab.id)
        }
        variant="vertical"
        collapsed={shared.verticalTabsCollapsed}
        favoriteTile={favoriteTile}
        reducedMotion={shared.ecoReducedMotion}
        groupColorHex={groupColorHex}
        islandColorHex={islandColorHex}
        workspaceColorHex={shared.workspaceColorById.get(tab.workspaceId)}
        unifiedMode={unifiedMode}
        inGroupContainer={inGroupContainer}
        onActivate={shared.onActivate}
        onMultiSelect={shared.onMultiSelect}
        onClose={shared.onClose}
        onToggleMute={shared.onToggleMute}
        onSplitWithTab={shared.onSplitWithTab}
        onContextMenu={shared.onContextMenu}
        onPointerDownTab={shared.onPointerDownTab}
        isDragging={dragState?.tabId === tab.id}
        isDetaching={dragState?.tabId === tab.id && dragState.isDetaching}
        dragStyle={dragStyle}
        dropIndicator={dropIndicator}
        onHoverStart={shared.onHoverStart}
        onHoverEnd={shared.onHoverEnd}
      />
    );
  }
);
VerticalTabRow.displayName = 'VerticalTabRow';
