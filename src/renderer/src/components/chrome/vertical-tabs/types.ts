import type React from 'react';
import { LAYOUT_TOKENS } from '@shared/generatedTokens';
import type { SplitViewState, Tab, TabGroup } from '@shared/types';
import { segmentUnpinnedIntoIslands } from '../../../store/tabIslands';
import type { ActiveTabDragState } from '../../../hooks/useTabDrag';

export const VERTICAL_WIDTH_KEY = 'aether.verticalTabsWidth';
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
  | { kind: 'island'; key: string; islandKey: string; colorHex: string; tabs: Tab[] };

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
  const groupCounts = new Map<string, number>();
  const groupPreviews = new Map<string, Tab[]>();
  for (const tab of unpinnedTabs) {
    if (tab.groupId && groupMap.has(tab.groupId)) {
      groupCounts.set(tab.groupId, (groupCounts.get(tab.groupId) ?? 0) + 1);
      const preview = groupPreviews.get(tab.groupId);
      if (!preview) {
        groupPreviews.set(tab.groupId, [tab]);
      } else if (preview.length < 3) {
        preview.push(tab);
      }
    }
  }
  const seenCollapsedGroups = new Set<string>();
  const hasFilter = Boolean(filter.trim());

  let i = 0;
  while (i < unpinnedTabs.length) {
    const tab = unpinnedTabs[i];
    if (!tab) break;
    if (tab.groupId && groupMap.has(tab.groupId)) {
      const grp = groupMap.get(tab.groupId)!;
      let j = i + 1;
      while (j < unpinnedTabs.length && unpinnedTabs[j]?.groupId === grp.id) {
        j++;
      }
      const segmentTabs = unpinnedTabs.slice(i, j);
      const totalCount = groupCounts.get(grp.id) ?? segmentTabs.length;
      const isGroupCollapsed = grp.collapsed && !hasFilter;
      if (isGroupCollapsed) {
        if (!seenCollapsedGroups.has(grp.id)) {
          seenCollapsedGroups.add(grp.id);
          entries.push({
            kind: 'group',
            key: `v-grp-${grp.id}-${i}`,
            group: grp,
            tabs: segmentTabs,
            previewTabs: groupPreviews.get(grp.id) ?? segmentTabs.slice(0, 3),
            totalCount,
            collapsed: true,
          });
        }
      } else {
        entries.push({
          kind: 'group',
          key: `v-grp-${grp.id}-${i}`,
          group: grp,
          tabs: segmentTabs,
          totalCount,
          collapsed: false,
        });
      }
      i = j;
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
  onPointerDownTab: (e: React.PointerEvent<HTMLDivElement>, tab: Tab) => void;
  onHoverStart: (tab: Tab, rect: DOMRect) => void;
  onHoverEnd: (tabId: string) => void;
  onCreateTabInGroup?: (groupId: string) => void;
  onSplitWithTab?: (tabId: string) => void;
}
