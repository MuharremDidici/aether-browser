import type { Tab } from '@shared/types';
import { logIgnoredError } from '../utils/logIgnoredError';
import type { ActiveTabDragState, TabDropTarget } from './tabDragUtils';

export interface DispatchTabDropParams {
  tab: Tab;
  finalState: ActiveTabDragState;
  finalTargetGroupId: string | null;
  finalDirectUngroupedHit: boolean;
  totalTabCount: number;
  screenX: number;
  screenY: number;
  onReorder: (fromId: string, toId: string, placeAfter: boolean) => void | Promise<void>;
  onDropOnGroup?: (
    tabId: string,
    groupId: string | null,
    dropTarget: TabDropTarget | null
  ) => void | Promise<void>;
  onDetachToWindow: (
    tabId: string,
    pos: { screenX: number; screenY: number }
  ) => void | Promise<void>;
}

function runDropCallback(scope: string, result: void | Promise<void>): void {
  if (result && typeof (result as Promise<void>).catch === 'function') {
    void (result as Promise<void>).catch((err) => {
      logIgnoredError(scope, err);
    });
  }
}

export function dispatchTabDrop(params: DispatchTabDropParams): void {
  const {
    tab,
    finalState,
    finalTargetGroupId,
    finalDirectUngroupedHit,
    totalTabCount,
    screenX,
    screenY,
    onReorder,
    onDropOnGroup,
    onDetachToWindow,
  } = params;

  if (finalState.isDetaching && totalTabCount > 1) {
    runDropCallback(
      'useTabDrag.detachToWindow',
      onDetachToWindow(tab.id, {
        screenX: Math.round(screenX),
        screenY: Math.round(screenY),
      })
    );
    return;
  }

  if (!tab.isPinned && onDropOnGroup) {
    const hoveredGroupId = finalState.hoveredGroupId ?? null;
    const currentGroupId = tab.groupId ?? null;
    const hasDropTarget = Boolean(
      finalState.dropTarget && finalState.dropTarget.targetTabId !== tab.id
    );
    if (hoveredGroupId !== null && hoveredGroupId !== currentGroupId) {
      runDropCallback(
        'useTabDrag.dropOnGroup',
        onDropOnGroup(tab.id, hoveredGroupId, hasDropTarget ? finalState.dropTarget : null)
      );
    } else if (hoveredGroupId === null && currentGroupId !== null) {
      if (hasDropTarget && finalState.dropTarget) {
        if (finalTargetGroupId === null) {
          runDropCallback(
            'useTabDrag.dropOnUngrouped',
            onDropOnGroup(tab.id, null, finalState.dropTarget)
          );
        } else {
          runDropCallback(
            'useTabDrag.reorder',
            onReorder(tab.id, finalState.dropTarget.targetTabId, finalState.dropTarget.placeAfter)
          );
        }
      } else if (finalDirectUngroupedHit) {
        runDropCallback('useTabDrag.ungroup', onDropOnGroup(tab.id, null, null));
      }
    } else if (hasDropTarget && finalState.dropTarget) {
      runDropCallback(
        'useTabDrag.reorder',
        onReorder(tab.id, finalState.dropTarget.targetTabId, finalState.dropTarget.placeAfter)
      );
    }
    return;
  }

  if (finalState.dropTarget && finalState.dropTarget.targetTabId !== tab.id) {
    runDropCallback(
      'useTabDrag.reorder',
      onReorder(tab.id, finalState.dropTarget.targetTabId, finalState.dropTarget.placeAfter)
    );
  }
}

/**
 * Computes a keyboard reorder target within the same pin tier (`isPinned === tab.isPinned`).
 * Returns `null` if the tab cannot move further in the requested direction.
 */
export function computeTabMoveTarget(
  tabs: readonly Pick<Tab, 'id' | 'isPinned'>[],
  tabId: string,
  offset: number
): TabDropTarget | null {
  if (!offset || !Number.isFinite(offset)) return null;
  const source = tabs.find((t) => t.id === tabId);
  if (!source) return null;
  const tier = tabs.filter((t) => t.isPinned === source.isPinned);
  const currentIdx = tier.findIndex((t) => t.id === tabId);
  if (currentIdx === -1) return null;
  const targetIdx = Math.max(0, Math.min(tier.length - 1, currentIdx + Math.trunc(offset)));
  if (targetIdx === currentIdx) return null;
  const target = tier[targetIdx];
  if (!target) return null;
  return {
    targetTabId: target.id,
    placeAfter: targetIdx > currentIdx,
  };
}

/**
 * Reorders a tab by `offset` within its pin tier for keyboard accessibility (UX-04),
 * invoking `onReorder` with safe rejection logging. Returns `true` if a move was dispatched.
 */
export function moveTabByOffset(
  tabs: readonly Pick<Tab, 'id' | 'isPinned'>[],
  tabId: string,
  offset: number,
  onReorder: (fromId: string, toId: string, placeAfter: boolean) => void | Promise<void>
): boolean {
  const target = computeTabMoveTarget(tabs, tabId, offset);
  if (!target) return false;
  runDropCallback('useTabDrag.moveTabByOffset', onReorder(tabId, target.targetTabId, target.placeAfter));
  return true;
}
