import type React from 'react';
import type { Tab } from '@shared/types';

export interface StripBounds {
  left: number;
  right: number;
  top: number;
  bottom: number;
}

export interface TabCandidateRect {
  tabId: string;
  isPinned: boolean;
  start: number;
  end: number;
  left?: number;
  right?: number;
  top?: number;
  bottom?: number;
  groupId?: string | null;
}

export interface GroupDropZoneRect {
  groupId: string;
  left: number;
  right: number;
  top: number;
  bottom: number;
}

export interface TabDropTarget {
  targetTabId: string;
  placeAfter: boolean;
}

export interface ActiveTabDragState {
  tabId: string;
  tab: Tab;
  clientX: number;
  clientY: number;
  deltaX: number;
  deltaY: number;
  draggedSize: number;
  draggedIndex: number;
  targetIndex: number;
  isDetaching: boolean;
  dropTarget: TabDropTarget | null;
  hoveredGroupId?: string | null;
  is2DGrid?: boolean;
  gridSlotOffsets?: Record<string, { dx: number; dy: number }>;
}

export const DRAG_ACTIVATION_PX = 6;

const IDENTITY_SHIFT_STYLE: React.CSSProperties = Object.freeze({
  transform: 'translate3d(0px, 0px, 0)',
  transition: 'transform 160ms cubic-bezier(0.2, 0.8, 0.2, 1)',
});
const orderedIndexMapCache = new WeakMap<string[], Map<string, number>>();

function getTabIndexInOrder(orderedMatchingTabIds: string[], tabId: string): number {
  let indexMap = orderedIndexMapCache.get(orderedMatchingTabIds);
  if (!indexMap) {
    indexMap = new Map<string, number>();
    for (let i = 0; i < orderedMatchingTabIds.length; i += 1) {
      const id = orderedMatchingTabIds[i];
      if (id !== undefined) indexMap.set(id, i);
    }
    orderedIndexMapCache.set(orderedMatchingTabIds, indexMap);
  }
  return indexMap.get(tabId) ?? -1;
}

type TabCandidate2DRect = TabCandidateRect & {
  left: number;
  right: number;
  top: number;
  bottom: number;
};

export function is2DGridRect(c: TabCandidateRect): c is TabCandidate2DRect {
  return (
    typeof c.left === 'number' &&
    typeof c.right === 'number' &&
    typeof c.top === 'number' &&
    typeof c.bottom === 'number'
  );
}

export function is2DGridLayout(matching: TabCandidateRect[]): matching is TabCandidate2DRect[] {
  if (matching.length <= 1 || !matching.every(is2DGridRect)) {
    return false;
  }
  const rects = matching.filter(is2DGridRect);
  return rects.some((a, i) =>
    rects.some(
      (b, j) =>
        i !== j &&
        Math.abs((a.top + a.bottom) / 2 - (b.top + b.bottom) / 2) <
          Math.min(a.bottom - a.top, b.bottom - b.top) * 0.5 &&
        Math.abs((a.left + a.right) / 2 - (b.left + b.right) / 2) > 4
    )
  );
}

/**
 * Computes each tab's live CSS transform during an active pointer drag so the dragged
 * tab follows the cursor smoothly while sibling tabs glide out of the way.
 */
export function getTabDragTransformStyle(
  dragState: ActiveTabDragState | null,
  tabId: string,
  tabIsPinned: boolean,
  orientation: 'horizontal' | 'vertical',
  orderedMatchingTabIds: string[]
): React.CSSProperties | undefined {
  if (!dragState || dragState.tab.isPinned !== tabIsPinned) {
    return undefined;
  }

  if (tabId === dragState.tabId) {
    if (dragState.isDetaching) {
      return {
        transform: 'scale(0.84)',
        opacity: 0,
        transition: 'transform 140ms cubic-bezier(0.2, 0.8, 0.2, 1), opacity 120ms ease',
      };
    }
    const tx = dragState.is2DGrid || orientation === 'horizontal' ? dragState.deltaX : 0;
    const ty = dragState.is2DGrid || orientation === 'vertical' ? dragState.deltaY : 0;
    return {
      transform: `translate3d(${Math.round(tx)}px, ${Math.round(ty)}px, 0) scale(1.02)`,
      transition: 'none',
      zIndex: 30,
    };
  }

  if (dragState.isDetaching || dragState.draggedIndex < 0 || dragState.targetIndex < 0) {
    return undefined;
  }

  const myIndex = getTabIndexInOrder(orderedMatchingTabIds, tabId);
  if (myIndex === -1) return undefined;

  if (dragState.is2DGrid) {
    const off = dragState.gridSlotOffsets?.[tabId];
    if (!off || (off.dx === 0 && off.dy === 0)) {
      return IDENTITY_SHIFT_STYLE;
    }
    return {
      transform: `translate3d(${Math.round(off.dx)}px, ${Math.round(off.dy)}px, 0)`,
      transition: 'transform 160ms cubic-bezier(0.2, 0.8, 0.2, 1)',
    };
  }

  const { draggedIndex, targetIndex, draggedSize } = dragState;
  const shiftUnit = draggedSize + (orientation === 'horizontal' ? 2 : 6);
  let shift = 0;

  if (draggedIndex < targetIndex && myIndex > draggedIndex && myIndex <= targetIndex) {
    shift = -shiftUnit;
  } else if (draggedIndex > targetIndex && myIndex >= targetIndex && myIndex < draggedIndex) {
    shift = shiftUnit;
  }

  if (shift === 0) {
    return IDENTITY_SHIFT_STYLE;
  }

  return {
    transform:
      orientation === 'horizontal'
        ? `translate3d(${Math.round(shift)}px, 0px, 0)`
        : `translate3d(0px, ${Math.round(shift)}px, 0)`,
    transition: 'transform 160ms cubic-bezier(0.2, 0.8, 0.2, 1)',
  };
}

/**
 * Determines whether the pointer has left the tab strip far enough to tear the tab off into a new window.
 */
export function shouldTearOffTab(params: {
  orientation: 'horizontal' | 'vertical';
  clientX: number;
  clientY: number;
  stripRect: StripBounds;
  viewportWidth: number;
  viewportHeight: number;
  dir?: 'ltr' | 'rtl';
}): boolean {
  const { orientation, clientX, clientY, stripRect, viewportWidth, viewportHeight, dir } = params;
  if (orientation === 'horizontal') {
    return (
      clientY > stripRect.bottom + 36 ||
      clientY < stripRect.top - 28 ||
      clientX < -24 ||
      clientX > viewportWidth + 24
    );
  }
  const isRtl =
    dir !== undefined
      ? dir === 'rtl'
      : typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
  if (isRtl) {
    return (
      clientX < stripRect.left - 48 ||
      clientX > stripRect.right + 24 ||
      clientY < -24 ||
      clientY > viewportHeight + 24
    );
  }
  return (
    clientX > stripRect.right + 48 ||
    clientX < stripRect.left - 24 ||
    clientY < -24 ||
    clientY > viewportHeight + 24
  );
}

/**
 * Resolves the target tab and insertion side (`before` / `after`) from pointer coordinates,
 * keeping pinned and unpinned tabs strictly isolated and ignoring no-op self-adjacent edges.
 */
export function resolveTabDropTarget(params: {
  pointerPos: number;
  pointerX?: number;
  pointerY?: number;
  candidates: TabCandidateRect[];
  draggedTabId: string;
  draggedIsPinned: boolean;
}): TabDropTarget | null {
  const { pointerPos, pointerX, pointerY, candidates, draggedTabId, draggedIsPinned } = params;
  const matching = candidates.filter((c) => c.isPinned === draggedIsPinned);
  if (matching.length === 0) return null;

  const draggedIdx = matching.findIndex((c) => c.tabId === draggedTabId);

  if (typeof pointerX === 'number' && typeof pointerY === 'number' && is2DGridLayout(matching)) {
    let chosenIdx = matching.findIndex(
      (c) =>
        pointerX >= c.left &&
        pointerX <= c.right &&
        pointerY >= c.top &&
        pointerY <= c.bottom
    );
    if (chosenIdx === -1) {
      let bestDist = Infinity;
      for (let i = 0; i < matching.length; i++) {
        const c = matching[i];
        if (!c) continue;
        const cx = (c.left + c.right) / 2;
        const cy = (c.top + c.bottom) / 2;
        const d = Math.hypot(pointerX - cx, pointerY - cy);
        if (d < bestDist) {
          bestDist = d;
          chosenIdx = i;
        }
      }
    }
    const chosen = matching[chosenIdx];
    if (!chosen || chosen.tabId === draggedTabId) return null;
    const cx = (chosen.left + chosen.right) / 2;
    const placeAfter = pointerX >= cx;
    if (draggedIdx !== -1) {
      if (chosenIdx === draggedIdx - 1 && placeAfter) return null;
      if (chosenIdx === draggedIdx + 1 && !placeAfter) return null;
    }
    return { targetTabId: chosen.tabId, placeAfter };
  }

  let chosenIdx = matching.findIndex((c) => pointerPos >= c.start && pointerPos <= c.end);
  if (chosenIdx === -1) {
    const firstMatch = matching[0];
    const lastMatch = matching[matching.length - 1];
    if (!firstMatch || !lastMatch) return null;
    if (pointerPos < firstMatch.start) {
      chosenIdx = 0;
    } else if (pointerPos > lastMatch.end) {
      chosenIdx = matching.length - 1;
    } else {
      let bestDist = Infinity;
      for (let i = 0; i < matching.length; i++) {
        const item = matching[i];
        if (!item) continue;
        const mid = (item.start + item.end) / 2;
        const d = Math.abs(pointerPos - mid);
        if (d < bestDist) {
          bestDist = d;
          chosenIdx = i;
        }
      }
    }
  }

  const chosen = matching[chosenIdx];
  if (!chosen || chosen.tabId === draggedTabId) return null;

  const mid = (chosen.start + chosen.end) / 2;
  const placeAfter = pointerPos >= mid;

  if (draggedIdx !== -1) {
    if (chosenIdx === draggedIdx - 1 && placeAfter) return null;
    if (chosenIdx === draggedIdx + 1 && !placeAfter) return null;
  }

  return { targetTabId: chosen.tabId, placeAfter };
}
