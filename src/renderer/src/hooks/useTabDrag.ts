import { useCallback, useEffect, useRef, useState } from 'react';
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
  isDetaching: boolean;
  dropTarget: TabDropTarget | null;
}

const DRAG_ACTIVATION_PX = 6;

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
}): boolean {
  const { orientation, clientX, clientY, stripRect, viewportWidth, viewportHeight } = params;
  if (orientation === 'horizontal') {
    return (
      clientY > stripRect.bottom + 36 ||
      clientY < stripRect.top - 28 ||
      clientX < -24 ||
      clientX > viewportWidth + 24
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
  candidates: TabCandidateRect[];
  draggedTabId: string;
  draggedIsPinned: boolean;
}): TabDropTarget | null {
  const { pointerPos, candidates, draggedTabId, draggedIsPinned } = params;
  const matching = candidates.filter((c) => c.isPinned === draggedIsPinned);
  if (matching.length === 0) return null;

  const draggedIdx = matching.findIndex((c) => c.tabId === draggedTabId);

  let chosenIdx = matching.findIndex((c) => pointerPos >= c.start && pointerPos <= c.end);
  if (chosenIdx === -1) {
    if (pointerPos < matching[0].start) {
      chosenIdx = 0;
    } else if (pointerPos > matching[matching.length - 1].end) {
      chosenIdx = matching.length - 1;
    } else {
      let bestDist = Infinity;
      for (let i = 0; i < matching.length; i++) {
        const mid = (matching[i].start + matching[i].end) / 2;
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

interface UseTabDragOptions {
  orientation: 'horizontal' | 'vertical';
  stripRef: React.RefObject<HTMLElement | null>;
  totalWindowTabCount: number;
  onReorder: (fromId: string, toId: string, placeAfter: boolean) => void | Promise<void>;
  onDetachToWindow: (
    tabId: string,
    pos: { screenX: number; screenY: number }
  ) => void | Promise<void>;
  onStartWindowDrag: () => void;
}

export function useTabDrag({
  orientation,
  stripRef,
  totalWindowTabCount,
  onReorder,
  onDetachToWindow,
  onStartWindowDrag,
}: UseTabDragOptions) {
  const [dragState, setDragState] = useState<ActiveTabDragState | null>(null);
  const cleanupRef = useRef<(() => void) | null>(null);

  const totalCountRef = useRef(totalWindowTabCount);
  totalCountRef.current = totalWindowTabCount;
  const onReorderRef = useRef(onReorder);
  onReorderRef.current = onReorder;
  const onDetachRef = useRef(onDetachToWindow);
  onDetachRef.current = onDetachToWindow;
  const onStartWindowDragRef = useRef(onStartWindowDrag);
  onStartWindowDragRef.current = onStartWindowDrag;

  useEffect(() => {
    return () => {
      cleanupRef.current?.();
      cleanupRef.current = null;
    };
  }, []);

  const handleTabPointerDown = useCallback(
    (e: React.PointerEvent<HTMLElement>, tab: Tab) => {
      if (e.button !== 0) return;
      const target = e.target as HTMLElement | null;
      if (target?.closest('button, .tab-action-btn')) return;

      cleanupRef.current?.();

      const startX = e.clientX;
      const startY = e.clientY;
      let active = false;
      let latestState: ActiveTabDragState | null = null;
      let prevUserSelect = '';

      const collectCandidates = (): TabCandidateRect[] => {
        const container = stripRef.current;
        if (!container) return [];
        const nodes = container.querySelectorAll<HTMLElement>('[data-tab-id]');
        const list: TabCandidateRect[] = [];
        nodes.forEach((el) => {
          const tid = el.dataset.tabId;
          if (!tid) return;
          const r = el.getBoundingClientRect();
          if (r.width <= 0 && r.height <= 0) return;
          list.push({
            tabId: tid,
            isPinned: el.dataset.tabPinned === 'true',
            start: orientation === 'horizontal' ? r.left : r.top,
            end: orientation === 'horizontal' ? r.right : r.bottom,
          });
        });
        return list;
      };

      const cleanup = () => {
        window.removeEventListener('pointermove', onPointerMove, true);
        window.removeEventListener('pointerup', onPointerUp, true);
        window.removeEventListener('pointercancel', onCancel, true);
        window.removeEventListener('keydown', onKeyDown, true);
        window.removeEventListener('blur', onCancel);
        if (active) {
          document.body.style.userSelect = prevUserSelect;
        }
        if (cleanupRef.current === cleanup) {
          cleanupRef.current = null;
        }
        setDragState(null);
        window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
      };

      const onCancel = () => {
        cleanup();
      };

      const onKeyDown = (ev: KeyboardEvent) => {
        if (ev.key === 'Escape') {
          ev.preventDefault();
          ev.stopPropagation();
          cleanup();
        }
      };

      const onPointerMove = (ev: PointerEvent) => {
        if ((ev.buttons & 1) !== 1) {
          cleanup();
          return;
        }
        const dist = Math.hypot(ev.clientX - startX, ev.clientY - startY);
        if (!active) {
          if (dist < DRAG_ACTIVATION_PX) return;
          active = true;
          prevUserSelect = document.body.style.userSelect;
          document.body.style.userSelect = 'none';
        }

        const stripEl = stripRef.current;
        const stripRect = stripEl
          ? stripEl.getBoundingClientRect()
          : { left: 0, right: window.innerWidth, top: 0, bottom: 40 };

        const isDetaching = shouldTearOffTab({
          orientation,
          clientX: ev.clientX,
          clientY: ev.clientY,
          stripRect,
          viewportWidth: window.innerWidth,
          viewportHeight: window.innerHeight,
        });

        if (isDetaching && totalCountRef.current <= 1) {
          cleanup();
          onStartWindowDragRef.current();
          return;
        }

        const dropTarget = isDetaching
          ? null
          : resolveTabDropTarget({
              pointerPos: orientation === 'horizontal' ? ev.clientX : ev.clientY,
              candidates: collectCandidates(),
              draggedTabId: tab.id,
              draggedIsPinned: tab.isPinned,
            });

        const nextState: ActiveTabDragState = {
          tabId: tab.id,
          tab,
          clientX: ev.clientX,
          clientY: ev.clientY,
          isDetaching,
          dropTarget,
        };
        latestState = nextState;
        setDragState(nextState);
        window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
      };

      const onPointerUp = (ev: PointerEvent) => {
        const finalState = latestState;
        cleanup();
        if (!active || !finalState) return;
        if (finalState.isDetaching && totalCountRef.current > 1) {
          void onDetachRef.current(tab.id, {
            screenX: Math.round(ev.screenX),
            screenY: Math.round(ev.screenY),
          });
        } else if (finalState.dropTarget && finalState.dropTarget.targetTabId !== tab.id) {
          void onReorderRef.current(
            tab.id,
            finalState.dropTarget.targetTabId,
            finalState.dropTarget.placeAfter
          );
        }
      };

      cleanupRef.current = cleanup;
      window.addEventListener('pointermove', onPointerMove, true);
      window.addEventListener('pointerup', onPointerUp, true);
      window.addEventListener('pointercancel', onCancel, true);
      window.addEventListener('keydown', onKeyDown, true);
      window.addEventListener('blur', onCancel);
    },
    [orientation, stripRef]
  );

  return { dragState, handleTabPointerDown };
}
