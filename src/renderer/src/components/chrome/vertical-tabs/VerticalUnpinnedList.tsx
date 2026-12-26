import React, { useState } from 'react';
import type { TabGroup } from '@shared/types';
import { getTabDragTransformStyle } from '../../../hooks/useTabDrag';
import { useApi } from '../../../store/useBrowserStore';
import { getGroupColorVar } from '../../../utils/theme';
import { fireAndForgetIpc } from '../../../utils/ipcHelpers';
import { TabIslandContextMenu, type IslandContextMenuState } from '../TabIslandContextMenu';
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
    const [islandContextMenu, setIslandContextMenu] = useState<IslandContextMenuState | null>(null);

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
            const { group, tabs: groupTabs, previewTabs, collapsed: isGroupCollapsed } = entry;
            const hex = getGroupColorVar(group.color);
            const isDropTarget = Boolean(
              dragState &&
                !dragState.isDetaching &&
                !dragState.tab.isPinned &&
                dragState.hoveredGroupId === group.id &&
                dragState.tab.groupId !== group.id
            );

            const cardStyle: React.CSSProperties = {
              backgroundColor: isDropTarget
                ? `color-mix(in srgb, ${hex} 14%, var(--aether-tonal-surface-low))`
                : `color-mix(in srgb, ${hex} 7%, var(--aether-tonal-surface-low))`,
              borderColor: isDropTarget
                ? hex
                : `color-mix(in srgb, ${hex} 26%, var(--aether-border))`,
              ...(isDropTarget
                ? ({
                    '--tw-ring-color': `color-mix(in srgb, ${hex} 50%, transparent)`,
                  } as React.CSSProperties)
                : {}),
            };

            return (
              <div
                key={entry.key}
                data-group-drop-id={group.id}
                style={cardStyle}
                className={`aether-group-card rounded-ae-xl border transition-[background-color,border-color,box-shadow] ${
                  verticalTabsCollapsed ? 'p-0.5 space-y-1' : 'p-1 space-y-1'
                } ${isDropTarget ? 'aether-group-drop-active ring-2' : ''}`}
              >
                <VerticalTabGroupHeader
                  group={group}
                  totalCount={entry.totalCount}
                  hex={hex}
                  memberTabs={previewTabs ?? groupTabs}
                  isGroupCollapsed={isGroupCollapsed}
                  verticalTabsCollapsed={verticalTabsCollapsed}
                  isDropTarget={isDropTarget}
                  onToggleCollapsed={() =>
                    fireAndForgetIpc(
                      api.groups.update(group.id, { collapsed: !group.collapsed }),
                      { label: 'VerticalUnpinnedList.toggleGroupCollapsed' }
                    )
                  }
                  onContextMenu={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    onOpenGroupContextMenu(group, e.clientX, e.clientY);
                  }}
                  onOpenMenu={(x, y) => onOpenGroupContextMenu(group, x, y)}
                  onCreateTabInGroup={shared.onCreateTabInGroup}
                />
                {!isGroupCollapsed && (
                  <>
                    {!verticalTabsCollapsed && (
                      <div
                        aria-hidden="true"
                        className="mx-1.5 h-px"
                        style={{
                          backgroundColor: `color-mix(in srgb, ${hex} 20%, var(--aether-border))`,
                        }}
                      />
                    )}
                    <div className={`relative space-y-0.5 ${verticalTabsCollapsed ? '' : 'ps-3'}`}>
                      {!verticalTabsCollapsed && (
                        <span
                          aria-hidden="true"
                          className="pointer-events-none absolute start-[5px] top-1.5 bottom-1.5 w-[2px] rounded-full"
                          style={{
                            backgroundColor: `color-mix(in srgb, ${hex} 42%, transparent)`,
                          }}
                        />
                      )}
                      {groupTabs.map((tab) => (
                        <VerticalTabRow
                          key={tab.id}
                          tab={tab}
                          shared={shared}
                          groupColorHex={hex}
                          inGroupContainer={true}
                          unifiedMode={isUnifiedStrip}
                          dragStyle={
                            isDropTarget ? VERTICAL_ROW_CONTAINMENT : getRowDragStyle(tab.id)
                          }
                          dropIndicator={getDropIndicator(tab.id)}
                        />
                      ))}
                    </div>
                  </>
                )}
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
              role="group"
              aria-label={entry.displayLabel}
              className={`aether-group-card rounded-ae-xl border transition-[background-color,border-color,box-shadow] ${
                verticalTabsCollapsed ? 'p-0.5 space-y-1' : 'p-1 space-y-1'
              }`}
              style={{
                backgroundColor: `color-mix(in srgb, ${entry.colorHex} 7%, var(--aether-tonal-surface-low))`,
                borderColor: `color-mix(in srgb, ${entry.colorHex} 26%, var(--aether-border))`,
              }}
            >
              <VerticalIslandHeader
                islandKey={entry.islandKey}
                displayLabel={entry.displayLabel}
                count={entry.tabs.length}
                colorHex={entry.colorHex}
                memberTabs={entry.tabs}
                isCollapsed={isCollapsed}
                verticalTabsCollapsed={verticalTabsCollapsed}
                dragStyle={getHeaderDragStyle(firstIslandTabId)}
                onToggleCollapsed={() => onToggleIslandCollapsed(entry.islandKey)}
                onUngroup={() => onUngroupIslandDomain(entry.islandKey)}
                onContextMenu={(e) => {
                  e.preventDefault();
                  e.stopPropagation();
                  setIslandContextMenu({
                    islandKey: entry.islandKey,
                    displayLabel: entry.displayLabel,
                    colorHex: entry.colorHex,
                    tabs: entry.tabs,
                    isCollapsed,
                    x: e.clientX,
                    y: e.clientY,
                  });
                }}
                onOpenMenu={(x, y) =>
                  setIslandContextMenu({
                    islandKey: entry.islandKey,
                    displayLabel: entry.displayLabel,
                    colorHex: entry.colorHex,
                    tabs: entry.tabs,
                    isCollapsed,
                    x,
                    y,
                  })
                }
              />

              {(!isCollapsed || verticalTabsCollapsed) && (
                <>
                  {!verticalTabsCollapsed && (
                    <div
                      aria-hidden="true"
                      className="mx-1.5 h-px"
                      style={{
                        backgroundColor: `color-mix(in srgb, ${entry.colorHex} 20%, var(--aether-border))`,
                      }}
                    />
                  )}
                  <div className={`relative space-y-0.5 ${verticalTabsCollapsed ? '' : 'ps-3'}`}>
                    {!verticalTabsCollapsed && (
                      <span
                        aria-hidden="true"
                        className="pointer-events-none absolute start-[5px] top-1.5 bottom-1.5 w-[2px] rounded-full"
                        style={{
                          backgroundColor: `color-mix(in srgb, ${entry.colorHex} 42%, transparent)`,
                        }}
                      />
                    )}
                    {entry.tabs.map((tab) => (
                      <VerticalTabRow
                        key={tab.id}
                        tab={tab}
                        shared={shared}
                        islandColorHex={entry.colorHex}
                        inGroupContainer={true}
                        unifiedMode={isUnifiedStrip}
                        dragStyle={getRowDragStyle(tab.id)}
                        dropIndicator={getDropIndicator(tab.id)}
                      />
                    ))}
                  </div>
                </>
              )}
            </div>
          );
        })}
        <TabIslandContextMenu
          state={islandContextMenu}
          onClose={() => setIslandContextMenu(null)}
          onToggleCollapsed={onToggleIslandCollapsed}
          onUngroup={onUngroupIslandDomain}
        />
      </>
    );
  }
);
VerticalUnpinnedList.displayName = 'VerticalUnpinnedList';
