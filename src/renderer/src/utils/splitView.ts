import type { SplitPaneSlot, SplitViewState, Tab } from '@shared/types';

export function getSplitPaneTabIds(splitView: SplitViewState): string[] {
  const ids: string[] = [];
  if (Array.isArray(splitView.panes)) {
    for (const slot of splitView.panes) {
      if (slot.tabId && !ids.includes(slot.tabId)) {
        ids.push(slot.tabId);
      }
    }
  }
  if (ids.length === 0) {
    if (splitView.leftTabId) ids.push(splitView.leftTabId);
    if (splitView.rightTabId && !ids.includes(splitView.rightTabId)) {
      ids.push(splitView.rightTabId);
    }
  }
  return ids;
}

export function isSplitViewShowingForTab(
  splitView: SplitViewState,
  activeTabId: string | null | undefined
): boolean {
  if (!splitView.enabled || !activeTabId) return false;
  return getSplitPaneTabIds(splitView).includes(activeTabId);
}

/**
 * Replaces `targetPaneIndex` with `nextTabId`. If `nextTabId` is already present
 * in another pane, swaps the two panes cleanly so every pane retains a unique tab.
 */
export function buildReplacedPaneSlots(
  currentSlots: SplitPaneSlot[],
  targetPaneIndex: number,
  nextTabId: string,
  tabs: Tab[]
): SplitPaneSlot[] {
  const nextTab = tabs.find((t) => t.id === nextTabId);
  const nextSlots: SplitPaneSlot[] = currentSlots.map((slot) => ({
    tabId: slot.tabId ?? null,
    workspaceId:
      slot.workspaceId ??
      (slot.tabId ? (tabs.find((t) => t.id === slot.tabId)?.workspaceId ?? null) : null),
  }));
  if (targetPaneIndex < 0 || targetPaneIndex >= nextSlots.length) {
    return nextSlots;
  }

  const existingIndex = nextSlots.findIndex((s) => s.tabId === nextTabId);
  if (existingIndex !== -1 && existingIndex !== targetPaneIndex) {
    const prevTarget = nextSlots[targetPaneIndex];
    const existingSlot = nextSlots[existingIndex];
    if (prevTarget && existingSlot) {
      nextSlots[targetPaneIndex] = existingSlot;
      nextSlots[existingIndex] = prevTarget;
    }
    return nextSlots;
  }

  nextSlots[targetPaneIndex] = {
    tabId: nextTabId,
    workspaceId: nextTab?.workspaceId ?? nextSlots[targetPaneIndex]?.workspaceId ?? null,
  };
  return nextSlots;
}
