import { useSyncExternalStore } from 'react';

// Lightweight multi-tab selection store shared between Titlebar, VerticalTabBar, and TabContextMenu
let selectedTabIdsState: string[] = [];
let selectionAnchorId: string | null = null;
const selectionListeners = new Set<() => void>();

function emitSelection(): void {
  for (const listener of selectionListeners) listener();
}

export function subscribeTabSelection(listener: () => void): () => void {
  selectionListeners.add(listener);
  return () => {
    selectionListeners.delete(listener);
  };
}

export function getSelectedTabIds(): string[] {
  return selectedTabIdsState;
}

export function useSelectedTabIds(): string[] {
  return useSyncExternalStore(subscribeTabSelection, getSelectedTabIds, getSelectedTabIds);
}

export function clearTabSelection(): void {
  if (selectedTabIdsState.length === 0 && selectionAnchorId === null) return;
  selectedTabIdsState = [];
  selectionAnchorId = null;
  emitSelection();
}

export function toggleTabSelection(tabId: string, anchorTabId?: string | null): void {
  const next = new Set(selectedTabIdsState);
  if (next.size === 0 && anchorTabId && anchorTabId !== tabId) {
    next.add(anchorTabId);
  }
  if (next.has(tabId)) {
    next.delete(tabId);
  } else {
    next.add(tabId);
  }
  selectionAnchorId = tabId;
  selectedTabIdsState = Array.from(next);
  emitSelection();
}

export function selectTabRange(
  orderedIds: string[],
  targetTabId: string,
  fallbackAnchorId?: string | null
): void {
  const anchor =
    (selectionAnchorId && orderedIds.includes(selectionAnchorId) ? selectionAnchorId : null) ??
    (fallbackAnchorId && orderedIds.includes(fallbackAnchorId) ? fallbackAnchorId : null) ??
    targetTabId;
  const start = orderedIds.indexOf(anchor);
  const end = orderedIds.indexOf(targetTabId);
  if (start === -1 || end === -1) {
    selectedTabIdsState = [targetTabId];
    selectionAnchorId = targetTabId;
    emitSelection();
    return;
  }
  const lo = Math.min(start, end);
  const hi = Math.max(start, end);
  selectedTabIdsState = orderedIds.slice(lo, hi + 1);
  if (!selectionAnchorId) selectionAnchorId = anchor;
  emitSelection();
}

export function pruneTabSelection(validIds: ReadonlySet<string>): void {
  if (selectedTabIdsState.length === 0) return;
  const filtered = selectedTabIdsState.filter((id) => validIds.has(id));
  if (filtered.length !== selectedTabIdsState.length) {
    selectedTabIdsState = filtered;
    if (selectionAnchorId && !validIds.has(selectionAnchorId)) {
      selectionAnchorId = filtered[0] ?? null;
    }
    emitSelection();
  }
}

/** Resets module-level multi-tab selection state for isolated unit tests (FE-17). */
export function resetTabSelectionForTests(): void {
  selectedTabIdsState = [];
  selectionAnchorId = null;
  selectionListeners.clear();
}
