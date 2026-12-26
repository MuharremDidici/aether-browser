import type React from 'react';
import { LAYOUT_TOKENS } from '@shared/generatedTokens';
import type { SplitViewState, Tab, TabGroup } from '@shared/types';
import { segmentUnpinnedIntoIslands } from '../../../store/tabIslands';
import type { ActiveTabDragState } from '../../../hooks/useTabDrag';

const VERTICAL_WIDTH_KEY = 'aether.verticalTabsWidth';
export const DEFAULT_VERTICAL_WIDTH = LAYOUT_TOKENS.verticalRailDefaultWidth;
export const MIN_VERTICAL_WIDTH = LAYOUT_TOKENS.verticalRailMinWidth;
export const MAX_VERTICAL_WIDTH = LAYOUT_TOKENS.verticalRailMaxWidth;

export const VERTICAL_ROW_CONTAINMENT: React.CSSProperties = {
  contentVisibility: 'auto',
  containIntrinsicSize: 'auto 36px',
};

export function loadSavedVerticalWidth(): number {
  try {
    const raw = localStorage.getItem(VERTICAL_WIDTH_KEY);
    if (!raw) return DEFAULT_VERTICAL_WIDTH;
    const n = Number(raw);
    if (Number.isFinite(n)) {
      return Math.max(MIN_VERTICAL_WIDTH, Math.min(MAX_VERTICAL_WIDTH, Math.round(n)));
    }
  } catch {
    // ignore storage errors
  }
  return DEFAULT_VERTICAL_WIDTH;
}

export function persistVerticalWidth(width: number): void {
  try {
    localStorage.setItem(VERTICAL_WIDTH_KEY, String(width));
  } catch {
    // ignore storage errors
  }
}

export type VerticalUnpinnedEntry =
  | {
      kind: 'group';
      key: string;
      group: TabGroup;
      tabs: Tab[];
      previewTabs?: Tab[];
      totalCount: number;
      collapsed: boolean;
    }
  | { kind: 'single'; key: string; tab: Tab }
  | {
      kind: 'island';
      key: string;
      islandKey: string;
      displayLabel: string;
      colorHex: string;
      tabs: Tab[];
    };

/**
 * Build render entries in exact unpinnedTabs order so ungrouped tabs dragged
 * above groups never snap back.
 */
export function buildVerticalUnpinnedEntries(
  unpinnedTabs: Tab[],
  groupMap: Map<string, TabGroup>,
  filter: string,
  autoTabIslands: boolean,
  ungroupedDomains: string[]
): VerticalUnpinnedEntry[] {
  const entries: VerticalUnpinnedEntry[] = [];
  const groupMembersMap = new Map<string, Tab[]>();
  for (const tab of unpinnedTabs) {
    if (tab.groupId && groupMap.has(tab.groupId)) {
      const members = groupMembersMap.get(tab.groupId);
      if (members) {
        members.push(tab);
      } else {
        groupMembersMap.set(tab.groupId, [tab]);
      }
    }
  }
  const emittedGroupIds = new Set<string>();
  const hasFilter = Boolean(filter.trim());

  let i = 0;
  while (i < unpinnedTabs.length) {
    const tab = unpinnedTabs[i];
    if (!tab) break;
    if (tab.groupId && groupMap.has(tab.groupId)) {
      const grp = groupMap.get(tab.groupId)!;
      if (!emittedGroupIds.has(grp.id)) {
        emittedGroupIds.add(grp.id);
        const allMembersOfGroup = groupMembersMap.get(grp.id) ?? [tab];
        const isGroupCollapsed = grp.collapsed && !hasFilter;
        entries.push({
          kind: 'group',
          key: `v-grp-${grp.id}`,
          group: grp,
          tabs: allMembersOfGroup,
          previewTabs: allMembersOfGroup.slice(0, 3),
          totalCount: allMembersOfGroup.length,
          collapsed: isGroupCollapsed,
        });
      }
      i++;
      continue;
    }

    let j = i + 1;
    while (j < unpinnedTabs.length) {
      const next = unpinnedTabs[j];
      if (!next || (next.groupId && groupMap.has(next.groupId))) break;
      j++;
    }
    const ungroupedRun = unpinnedTabs.slice(i, j);
    const segments = segmentUnpinnedIntoIslands(ungroupedRun, autoTabIslands, ungroupedDomains);
    for (const seg of segments) {
      if (seg.type === 'single') {
        entries.push({ kind: 'single', key: seg.tab.id, tab: seg.tab });
      } else {
        entries.push({
          kind: 'island',
          key: `v-island-${seg.key}-${i}-${seg.startIndex}`,
          islandKey: seg.key,
          displayLabel: seg.displayLabel,
          colorHex: seg.colorHex,
          tabs: seg.tabs,
        });
      }
    }
    i = j;
  }
  return entries;
}

/**
 * Exact DOM-ordered visible unpinned tab IDs for useTabDrag & shift-selection.
 */
export function computeVisibleUnpinnedIds(
  entries: VerticalUnpinnedEntry[],
  activeTabId: string | null,
  collapsedDomains: Record<string, boolean>,
  verticalTabsCollapsed: boolean
): string[] {
  const ids: string[] = [];
  for (const entry of entries) {
    if (entry.kind === 'group') {
      if (!entry.collapsed) {
        for (const tab of entry.tabs) ids.push(tab.id);
      }
    } else if (entry.kind === 'single') {
      ids.push(entry.tab.id);
    } else {
      const hasActive = entry.tabs.some((x) => x.id === activeTabId);
      const isCollapsed = Boolean(collapsedDomains[entry.islandKey]) && !hasActive;
      if (!isCollapsed || verticalTabsCollapsed) {
        for (const tab of entry.tabs) ids.push(tab.id);
      }
    }
  }
  return ids;
}

export interface VerticalTabRowSharedProps {
  activeTabId: string | null;
  selectedSet: Set<string>;
  focusableTabId: string | null;
  splitView: SplitViewState;
  verticalTabsCollapsed: boolean;
  ecoReducedMotion: boolean;
  workspaceColorById: Map<string, string>;
  isUnifiedStrip: boolean;
  dragState: ActiveTabDragState | null;
  onActivate: (id: string) => void;
  onMultiSelect: (e: React.PointerEvent<HTMLDivElement>, tab: Tab) => void;
  onClose: (id: string) => void;
  onToggleMute: (id: string) => void;
  onContextMenu: (e: React.MouseEvent, tabId: string) => void;
  onReorder?: (fromId: string, toId: string, placeAfter: boolean) => void | Promise<void>;
  onPointerDownTab: (e: React.PointerEvent<HTMLDivElement>, tab: Tab) => void;
  onHoverStart: (tab: Tab, rect: DOMRect) => void;
  onHoverEnd: (tabId: string) => void;
  onCreateTabInGroup?: (groupId: string) => void;
  onSplitWithTab?: (tabId: string) => void;
}
