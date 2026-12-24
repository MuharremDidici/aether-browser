import React from 'react';
import { ChevronDown, ChevronRight, X } from 'lucide-react';
import type { SplitViewState, Tab, TabGroup } from '@shared/types';
import type { AetherAPI } from '@shared/ipc';
import { getIslandColor, getTabIslandKey } from '../../../store/tabIslands';
import { getTabDragTransformStyle, type ActiveTabDragState } from '../../../hooks/useTabDrag';
import { getGroupColorHex } from '../../../utils/theme';
import { TabItem } from '../../TabItem';
import type { GroupContextMenuState } from '../../TabGroupContextMenu';

interface SharedTabItemHandlers {
  capsule: boolean;
  ecoReducedMotion: boolean;
  activeTabId: string | null;
  focusableTabId: string | null;
  selectedSet: Set<string>;
  splitView: SplitViewState;
  workspaceColorHex: string;
  workspaceColorById: Map<string, string>;
  isUnifiedStrip: boolean;
  dragState: ActiveTabDragState | null;
  onActivate: (id: string) => void;
  onMultiSelect: (e: React.PointerEvent<HTMLDivElement>, tab: Tab) => void;
  onClose: (id: string) => void;
  onToggleMute: (id: string) => void;
  onContextMenu: (e: React.MouseEvent, tabId: string) => void;
  onPointerDownTab: (e: React.PointerEvent<HTMLDivElement>, tab: Tab) => void;
  onHoverStart: (tab: Tab, rect: DOMRect) => void;
  onHoverEnd: (tabId: string) => void;
}

export interface BuildHorizontalUnpinnedArgs extends SharedTabItemHandlers {
  api: AetherAPI;
  unpinnedTabs: Tab[];
  visibleUnpinnedIds: string[];
  groupMap: Map<string, TabGroup>;
  autoTabIslands: boolean;
  ungroupedDomains: string[];
  collapsedIslands: Record<string, boolean>;
  toggleIslandCollapsed: (domain: string) => void;
  ungroupIslandDomain: (domain: string) => void;
  setTabContextMenu: (menu: { tabId: string; x: number; y: number } | null) => void;
  setGroupContextMenu: (menu: GroupContextMenuState | null) => void;
  t: (key: string) => string;
}

export interface BuildHorizontalPinnedArgs extends SharedTabItemHandlers {
  pinnedTabs: Tab[];
  pinnedIds: string[];
}

export function buildHorizontalUnpinnedItems(args: BuildHorizontalUnpinnedArgs): React.ReactNode[] {
  const {
    api,
    capsule,
    ecoReducedMotion,
    unpinnedTabs,
    visibleUnpinnedIds,
    groupMap,
    activeTabId,
    focusableTabId,
    selectedSet,
    splitView,
    autoTabIslands,
    ungroupedDomains,
    collapsedIslands,
    toggleIslandCollapsed,
    ungroupIslandDomain,
    workspaceColorHex,
    workspaceColorById,
    isUnifiedStrip,
    onActivate,
    onMultiSelect,
    onClose,
    onToggleMute,
    onContextMenu,
    setTabContextMenu,
    setGroupContextMenu,
    dragState,
    onPointerDownTab,
    onHoverStart,
    onHoverEnd,
    t,
  } = args;

  const seenGroups = new Set<string>();
  const nodes: React.ReactNode[] = [];
  const ungroupedSet = new Set(ungroupedDomains);
  const groupCounts = new Map<string, number>();
  for (const ut of unpinnedTabs) {
    if (ut.groupId && groupMap.has(ut.groupId)) {
      groupCounts.set(ut.groupId, (groupCounts.get(ut.groupId) ?? 0) + 1);
    }
  }

  const isPlainUnpinnedAt = (idx: number): boolean => {
    const candidate = unpinnedTabs[idx];
    if (!candidate) return false;
    if (candidate.groupId && groupMap.has(candidate.groupId)) return false;
    const key = getTabIslandKey(candidate, autoTabIslands, ungroupedSet);
    if (key) {
      const prevSame =
        idx > 0 &&
        unpinnedTabs[idx - 1] &&
        !(unpinnedTabs[idx - 1]!.groupId && groupMap.has(unpinnedTabs[idx - 1]!.groupId!)) &&
        getTabIslandKey(unpinnedTabs[idx - 1]!, autoTabIslands, ungroupedSet) === key;
      const nextSame =
        idx + 1 < unpinnedTabs.length &&
        unpinnedTabs[idx + 1] &&
        !(unpinnedTabs[idx + 1]!.groupId && groupMap.has(unpinnedTabs[idx + 1]!.groupId!)) &&
        getTabIslandKey(unpinnedTabs[idx + 1]!, autoTabIslands, ungroupedSet) === key;
      if (prevSame || nextSame) return false;
    }
    return true;
  };

  let i = 0;
  while (i < unpinnedTabs.length) {
    const tab = unpinnedTabs[i];
    if (!tab) break;
    if (tab.groupId && groupMap.has(tab.groupId)) {
      const grp = groupMap.get(tab.groupId)!;
      const hex = getGroupColorHex(grp.color);
      let j = i + 1;
      while (j < unpinnedTabs.length && unpinnedTabs[j]?.groupId === grp.id) {
        j++;
      }
      const segmentTabs = unpinnedTabs.slice(i, j);
      if (grp.collapsed) {
        if (!seenGroups.has(grp.id)) {
          seenGroups.add(grp.id);
          const count = groupCounts.get(grp.id) ?? segmentTabs.length;
          nodes.push(
            <button
              key={`grp-${grp.id}-${i}`}
              type="button"
              aria-expanded={false}
              onClick={() => api.groups.update(grp.id, { collapsed: false })}
              onContextMenu={(e) => {
                e.preventDefault();
                e.stopPropagation();
                setTabContextMenu(null);
                setGroupContextMenu({ group: grp, x: e.clientX, y: e.clientY });
              }}
              className={`app-no-drag flex items-center gap-1.5 h-[calc(var(--aether-tab-h,34px)-8px)] px-2 rounded-ae-md border text-micro font-semibold text-chrome shrink-0 hover:opacity-90 ${
                capsule
                  ? 'transition-[opacity,transform] active:scale-[0.97]'
                  : 'mb-[4px] transition-opacity'
              }`}
              style={{
                backgroundColor: `${hex}24`,
                borderColor: `${hex}4d`,
              }}
              title={`${grp.name} (${count})`}
            >
              <span
                aria-hidden="true"
                className="w-2 h-2 rounded-full shrink-0"
                style={{ backgroundColor: hex }}
              />
              <ChevronRight className="w-3 h-3 text-chrome-muted rtl:rotate-180" />
              <span className={`${capsule ? 'max-w-[84px]' : 'max-w-[96px]'} truncate`}>
                {grp.name}
              </span>
              <span className="px-1.5 py-0.5 rounded-ae-md bg-tonal-tile/85 text-chrome-muted font-mono text-micro tabular-nums">
                {count}
              </span>
            </button>
          );
        }
        i = j;
        continue;
      }

      const totalGroupCount = groupCounts.get(grp.id) ?? segmentTabs.length;
      const isContinuation = seenGroups.has(grp.id);
      seenGroups.add(grp.id);
      const firstSegmentTabId = segmentTabs[0]?.id;
      const groupHeaderDragStyle =
        dragState &&
        !dragState.tab.isPinned &&
        !dragState.isDetaching &&
        firstSegmentTabId &&
        dragState.tabId !== firstSegmentTabId
          ? getTabDragTransformStyle(
              dragState,
              firstSegmentTabId,
              false,
              'horizontal',
              visibleUnpinnedIds
            )
          : undefined;

      nodes.push(
        <button
          key={`grp-${grp.id}-${i}`}
          type="button"
          aria-expanded={true}
          onClick={() => api.groups.update(grp.id, { collapsed: true })}
          onContextMenu={(e) => {
            e.preventDefault();
            e.stopPropagation();
            setTabContextMenu(null);
            setGroupContextMenu({ group: grp, x: e.clientX, y: e.clientY });
          }}
          className={`app-no-drag flex items-center gap-1.5 h-[calc(var(--aether-tab-h,34px)-8px)] px-2 rounded-ae-md border text-micro font-semibold text-chrome shrink-0 hover:opacity-90 ${
            capsule
              ? 'transition-[opacity,transform] active:scale-[0.97]'
              : 'mb-[4px] transition-opacity'
          }`}
          style={{
            backgroundColor: `${hex}24`,
            borderColor: `${hex}4d`,
            ...groupHeaderDragStyle,
          }}
          title={`${grp.name} (${totalGroupCount})`}
        >
          <span
            aria-hidden="true"
            className="w-2 h-2 rounded-full shrink-0"
            style={{ backgroundColor: hex }}
          />
          <ChevronDown className="w-3 h-3 text-chrome-muted" />
          <span className={`${capsule ? 'max-w-[84px]' : 'max-w-[96px]'} truncate`}>
            {grp.name}
          </span>
          {isContinuation && (
            <span className="px-1.5 py-0.5 rounded-ae-md bg-tonal-tile/85 text-chrome-muted font-mono text-micro tabular-nums">
              {segmentTabs.length}
            </span>
          )}
        </button>
      );

      for (const segTab of segmentTabs) {
        nodes.push(
          <TabItem
            key={segTab.id}
            tab={segTab}
            isActive={segTab.id === activeTabId}
            isSelected={selectedSet.has(segTab.id)}
            tabIndex={segTab.id === focusableTabId ? 0 : -1}
            isInSplit={
              splitView.enabled &&
              (splitView.leftTabId === segTab.id || splitView.rightTabId === segTab.id)
            }
            variant="horizontal"
            capsule={capsule}
            reducedMotion={ecoReducedMotion}
            groupColorHex={hex}
            workspaceColorHex={workspaceColorById.get(segTab.workspaceId) ?? workspaceColorHex}
            unifiedMode={isUnifiedStrip}
            onActivate={onActivate}
            onMultiSelect={onMultiSelect}
            onClose={onClose}
            onToggleMute={onToggleMute}
            onContextMenu={onContextMenu}
            onPointerDownTab={onPointerDownTab}
            isDragging={dragState?.tabId === segTab.id}
            isDetaching={dragState?.tabId === segTab.id && dragState.isDetaching}
            dragStyle={getTabDragTransformStyle(
              dragState,
              segTab.id,
              segTab.isPinned,
              'horizontal',
              visibleUnpinnedIds
            )}
            dropIndicator={null}
            onHoverStart={onHoverStart}
            onHoverEnd={onHoverEnd}
          />
        );
      }
      i = j;
      continue;
    }

    const islandKey = getTabIslandKey(tab, autoTabIslands, ungroupedSet);
    if (islandKey) {
      let j = i + 1;
      while (j < unpinnedTabs.length) {
        const next = unpinnedTabs[j];
        if (!next) break;
        if (next.groupId && groupMap.has(next.groupId)) break;
        const nextKey = getTabIslandKey(next, autoTabIslands, ungroupedSet);
        if (nextKey !== islandKey) break;
        j++;
      }

      if (j - i >= 2) {
        const islandTabs = unpinnedTabs.slice(i, j);
        const islandId = `island-${islandKey}-${i}`;
        const colorHex = getIslandColor(islandKey);
        const hasActive = islandTabs.some((x) => x.id === activeTabId);
        const isCollapsed = Boolean(collapsedIslands[islandKey]) && !hasActive;
        const shortLabel = islandKey.split('.')[0] || islandKey;
        const firstIslandTabId = !isCollapsed ? islandTabs[0]?.id : undefined;
        const islandHeaderDragStyle =
          dragState &&
          !dragState.tab.isPinned &&
          !dragState.isDetaching &&
          firstIslandTabId &&
          dragState.tabId !== firstIslandTabId
            ? getTabDragTransformStyle(
                dragState,
                firstIslandTabId,
                false,
                'horizontal',
                visibleUnpinnedIds
              )
            : undefined;

        nodes.push(
          <div
            key={islandId}
            role="group"
            aria-label={islandKey}
            className={`relative flex gap-0.5 px-1 shrink-0 ${
              capsule
                ? 'items-center py-0.5 rounded-ae-xl border'
                : 'items-end pt-0.5 rounded-t-ae-xl border-x border-t border-transparent'
            }`}
            style={{
              backgroundColor: `${colorHex}14`,
              borderColor: `${colorHex}45`,
            }}
          >
            {!capsule && (
              <span
                aria-hidden="true"
                className="pointer-events-none absolute top-0 inset-x-2.5 h-[2px] rounded-full opacity-90"
                style={{ backgroundColor: colorHex }}
              />
            )}
            <div
              className={`app-no-drag flex items-center gap-0.5 h-[calc(var(--aether-tab-h,34px)-8px)] ps-1.5 pe-1 rounded-ae-md text-micro font-semibold shrink-0 border text-chrome ${
                capsule ? '' : 'mb-[4px]'
              }`}
              style={{
                backgroundColor: `${colorHex}24`,
                borderColor: `${colorHex}4d`,
                ...islandHeaderDragStyle,
              }}
            >
              <button
                type="button"
                aria-expanded={!isCollapsed}
                title={`${isCollapsed ? t('islands.expand') : t('islands.collapse')}: ${islandKey} (${islandTabs.length})`}
                onClick={() => toggleIslandCollapsed(islandKey)}
                className="flex items-center gap-1 hover:text-accent"
              >
                <span
                  aria-hidden="true"
                  className="w-2 h-2 rounded-full shrink-0"
                  style={{ backgroundColor: colorHex }}
                />
                {isCollapsed ? (
                  <ChevronRight className="w-2.5 h-2.5 text-chrome-muted rtl:rotate-180" />
                ) : (
                  <ChevronDown className="w-2.5 h-2.5 text-chrome-muted" />
                )}
                <span
                  className={`${capsule ? 'max-w-[58px]' : 'max-w-[64px]'} truncate capitalize`}
                >
                  {shortLabel}
                </span>
                <span className="font-mono text-chrome-muted tabular-nums">{islandTabs.length}</span>
              </button>
              <button
                type="button"
                aria-label={t('islands.ungroup')}
                title={t('islands.ungroup')}
                onClick={(e) => {
                  e.stopPropagation();
                  ungroupIslandDomain(islandKey);
                }}
                className="p-0.5 rounded-ae-md text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] transition-colors"
              >
                <X className="w-2.5 h-2.5" />
              </button>
            </div>
            {!isCollapsed &&
              islandTabs.map((it) => (
                <TabItem
                  key={it.id}
                  tab={it}
                  isActive={it.id === activeTabId}
                  isSelected={selectedSet.has(it.id)}
                  tabIndex={it.id === focusableTabId ? 0 : -1}
                  isInSplit={
                    splitView.enabled &&
                    (splitView.leftTabId === it.id || splitView.rightTabId === it.id)
                  }
                  variant="horizontal"
                  capsule={capsule}
                  reducedMotion={ecoReducedMotion}
                  islandColorHex={colorHex}
                  workspaceColorHex={workspaceColorById.get(it.workspaceId) ?? workspaceColorHex}
                  unifiedMode={isUnifiedStrip}
                  onActivate={onActivate}
                  onMultiSelect={onMultiSelect}
                  onClose={onClose}
                  onToggleMute={onToggleMute}
                  onContextMenu={onContextMenu}
                  onPointerDownTab={onPointerDownTab}
                  isDragging={dragState?.tabId === it.id}
                  isDetaching={dragState?.tabId === it.id && dragState.isDetaching}
                  dragStyle={getTabDragTransformStyle(
                    dragState,
                    it.id,
                    it.isPinned,
                    'horizontal',
                    visibleUnpinnedIds
                  )}
                  dropIndicator={null}
                  onHoverStart={onHoverStart}
                  onHoverEnd={onHoverEnd}
                />
              ))}
          </div>
        );
        i = j;
        continue;
      }
    }

    nodes.push(
      <TabItem
        key={tab.id}
        tab={tab}
        isActive={tab.id === activeTabId}
        isSelected={selectedSet.has(tab.id)}
        tabIndex={tab.id === focusableTabId ? 0 : -1}
        isInSplit={
          splitView.enabled && (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
        }
        variant="horizontal"
        capsule={capsule}
        reducedMotion={ecoReducedMotion}
        workspaceColorHex={workspaceColorById.get(tab.workspaceId) ?? workspaceColorHex}
        unifiedMode={isUnifiedStrip}
        onActivate={onActivate}
        onMultiSelect={onMultiSelect}
        onClose={onClose}
        onToggleMute={onToggleMute}
        onContextMenu={onContextMenu}
        onPointerDownTab={onPointerDownTab}
        isDragging={dragState?.tabId === tab.id}
        isDetaching={dragState?.tabId === tab.id && dragState.isDetaching}
        dragStyle={getTabDragTransformStyle(
          dragState,
          tab.id,
          tab.isPinned,
          'horizontal',
          visibleUnpinnedIds
        )}
        dropIndicator={null}
        onHoverStart={onHoverStart}
        onHoverEnd={onHoverEnd}
      />
    );

    if (!capsule) {
      const nextTab = unpinnedTabs[i + 1];
      if (
        nextTab &&
        isPlainUnpinnedAt(i + 1) &&
        tab.id !== activeTabId &&
        nextTab.id !== activeTabId &&
        dragState?.tabId !== tab.id &&
        dragState?.tabId !== nextTab.id
      ) {
        nodes.push(
          <div
            key={`sep-${tab.id}`}
            aria-hidden="true"
            className="w-px h-3.5 mb-2 bg-[var(--aether-border)] shrink-0"
          />
        );
      }
    }

    i++;
  }
  return nodes;
}

export function buildHorizontalPinnedTabs(args: BuildHorizontalPinnedArgs): React.ReactNode[] {
  const {
    capsule,
    pinnedTabs,
    pinnedIds,
    activeTabId,
    focusableTabId,
    selectedSet,
    splitView,
    ecoReducedMotion,
    workspaceColorHex,
    workspaceColorById,
    isUnifiedStrip,
    onActivate,
    onMultiSelect,
    onClose,
    onToggleMute,
    onContextMenu,
    onPointerDownTab,
    dragState,
    onHoverStart,
    onHoverEnd,
  } = args;

  return pinnedTabs.map((tab, pIdx) => {
    const nextPinned = pinnedTabs[pIdx + 1];
    const showPinnedSep =
      !capsule &&
      nextPinned &&
      tab.id !== activeTabId &&
      nextPinned.id !== activeTabId &&
      dragState?.tabId !== tab.id &&
      dragState?.tabId !== nextPinned.id;
    return (
      <React.Fragment key={tab.id}>
        <TabItem
          tab={tab}
          isActive={tab.id === activeTabId}
          isSelected={selectedSet.has(tab.id)}
          tabIndex={tab.id === focusableTabId ? 0 : -1}
          isInSplit={
            splitView.enabled &&
            (splitView.leftTabId === tab.id || splitView.rightTabId === tab.id)
          }
          variant="horizontal"
          capsule={capsule}
          reducedMotion={ecoReducedMotion}
          workspaceColorHex={workspaceColorById.get(tab.workspaceId) ?? workspaceColorHex}
          unifiedMode={isUnifiedStrip}
          onActivate={onActivate}
          onMultiSelect={onMultiSelect}
          onClose={onClose}
          onToggleMute={onToggleMute}
          onContextMenu={onContextMenu}
          onPointerDownTab={onPointerDownTab}
          isDragging={dragState?.tabId === tab.id}
          isDetaching={dragState?.tabId === tab.id && dragState.isDetaching}
          dragStyle={getTabDragTransformStyle(
            dragState,
            tab.id,
            tab.isPinned,
            'horizontal',
            pinnedIds
          )}
          dropIndicator={null}
          onHoverStart={onHoverStart}
          onHoverEnd={onHoverEnd}
        />
        {showPinnedSep && (
          <div
            aria-hidden="true"
            className="w-px h-3.5 mb-2 bg-[var(--aether-border)] shrink-0"
          />
        )}
      </React.Fragment>
    );
  });
}
