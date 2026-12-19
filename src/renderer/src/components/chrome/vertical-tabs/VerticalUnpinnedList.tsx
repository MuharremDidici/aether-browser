import React from 'react';
import type { TabGroup } from '@shared/types';
import { getTabDragTransformStyle } from '../../../hooks/useTabDrag';
import { useApi } from '../../../store/useBrowserStore';
import { getGroupColorHex } from '../../../utils/theme';
import {
  VERTICAL_ROW_CONTAINMENT,
  type VerticalTabRowSharedProps,
  type VerticalUnpinnedEntry,
} from './types';
import { VerticalIslandHeader, VerticalTabGroupHeader } from './VerticalTabGroupHeader';
import { VerticalTabRow } from './VerticalTabRow';

interface VerticalUnpinnedListProps {
  entries: VerticalUnpinnedEntry[];
  visibleUnpinnedIds: string[];
  collapsedDomains: Record<string, boolean>;
  shared: VerticalTabRowSharedProps;
  onToggleIslandCollapsed: (domain: string) => void;
  onUngroupIslandDomain: (domain: string) => void;
  onOpenGroupContextMenu: (group: TabGroup, x: number, y: number) => void;
}

export const VerticalUnpinnedList: React.FC<VerticalUnpinnedListProps> = React.memo(
  ({
    entries,
    visibleUnpinnedIds,
    collapsedDomains,
    shared,
    onToggleIslandCollapsed,
    onUngroupIslandDomain,
    onOpenGroupContextMenu,
  }) => {
    const api = useApi();
    const { activeTabId, verticalTabsCollapsed, dragState, isUnifiedStrip } = shared;

    const getDropIndicator = (tabId: string): 'before' | 'after' | null => {
      if (!dragState || dragState.isDetaching || dragState.dropTarget?.targetTabId !== tabId) {
        return null;
      }
      return dragState.dropTarget.placeAfter ? 'after' : 'before';
    };

    const getRowDragStyle = (tabId: string): React.CSSProperties =>
      getTabDragTransformStyle(dragState, tabId, false, 'vertical', visibleUnpinnedIds) ??
      VERTICAL_ROW_CONTAINMENT;

    const getHeaderDragStyle = (firstTabId?: string): React.CSSProperties | undefined =>
      dragState &&
      !dragState.tab.isPinned &&
      !dragState.isDetaching &&
      firstTabId &&
      dragState.tabId !== firstTabId
        ? getTabDragTransformStyle(dragState, firstTabId, false, 'vertical', visibleUnpinnedIds)
        : undefined;

    return (
      <>
        {entries.map((entry) => {
          if (entry.kind === 'group') {
            const { group, tabs: groupTabs, collapsed: isGroupCollapsed } = entry;
            const hex = getGroupColorHex(group.color);
            const firstGroupTabId = !isGroupCollapsed ? groupTabs[0]?.id : undefined;

            return (
              <div key={entry.key} className="space-y-1">
                <VerticalTabGroupHeader
                  group={group}
                  totalCount={entry.totalCount}
                  hex={hex}
                  isGroupCollapsed={isGroupCollapsed}
                  verticalTabsCollapsed={verticalTabsCollapsed}
                  dragStyle={getHeaderDragStyle(firstGroupTabId)}
                  onToggleCollapsed={() =>
                    api.groups.update(group.id, { collapsed: !group.collapsed })
                  }
                  onContextMenu={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    onOpenGroupContextMenu(group, e.clientX, e.clientY);
                  }}
                />
                {!isGroupCollapsed &&
                  groupTabs.map((tab) => (
                    <VerticalTabRow
                      key={tab.id}
                      tab={tab}
                      shared={shared}
                      groupColorHex={hex}
                      unifiedMode={isUnifiedStrip}
                      dragStyle={getRowDragStyle(tab.id)}
                      dropIndicator={getDropIndicator(tab.id)}
                    />
                  ))}
              </div>
            );
          }

          if (entry.kind === 'single') {
            const tab = entry.tab;
            return (
              <VerticalTabRow
                key={tab.id}
                tab={tab}
                shared={shared}
                unifiedMode={isUnifiedStrip}
                dragStyle={getRowDragStyle(tab.id)}
                dropIndicator={getDropIndicator(tab.id)}
              />
            );
          }

          const hasActive = entry.tabs.some((x) => x.id === activeTabId);
          const isCollapsed = Boolean(collapsedDomains[entry.islandKey]) && !hasActive;
          const firstIslandTabId =
            !isCollapsed || verticalTabsCollapsed ? entry.tabs[0]?.id : undefined;

          return (
            <div
              key={entry.key}
              className={`space-y-1 rounded-r-md border ${
                verticalTabsCollapsed ? 'p-0.5' : 'p-1'
              }`}
              style={{
                backgroundColor: `${entry.colorHex}14`,
                borderColor: `${entry.colorHex}45`,
              }}
            >
              {!verticalTabsCollapsed && (
                <VerticalIslandHeader
                  islandKey={entry.islandKey}
                  count={entry.tabs.length}
                  colorHex={entry.colorHex}
                  isCollapsed={isCollapsed}
                  dragStyle={getHeaderDragStyle(firstIslandTabId)}
                  onToggleCollapsed={() => onToggleIslandCollapsed(entry.islandKey)}
                  onUngroup={() => onUngroupIslandDomain(entry.islandKey)}
                />
              )}

              {(!isCollapsed || verticalTabsCollapsed) &&
                entry.tabs.map((tab) => (
                  <VerticalTabRow
                    key={tab.id}
                    tab={tab}
                    shared={shared}
                    islandColorHex={entry.colorHex}
                    unifiedMode={isUnifiedStrip}
                    dragStyle={getRowDragStyle(tab.id)}
                    dropIndicator={getDropIndicator(tab.id)}
                  />
                ))}
            </div>
          );
        })}
      </>
    );
  }
);
VerticalUnpinnedList.displayName = 'VerticalUnpinnedList';
