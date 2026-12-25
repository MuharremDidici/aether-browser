import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type React from 'react';
import type { Tab } from '@shared/types';
import { logIgnoredError } from '../utils/logIgnoredError';
import {
  DRAG_ACTIVATION_PX,
  getTabDragTransformStyle,
  resolveTabDropTarget,
  shouldTearOffTab,
  type ActiveTabDragState,
  type GroupDropZoneRect,
  type StripBounds,
  type TabCandidateRect,
  type TabDropTarget,
} from './tabDragUtils';
import {
  adjustCandidatesForScroll,
  adjustGroupZonesForScroll,
  applyActiveDragCssVars,
  clearActiveDragCssVars,
  collectGroupDropZones,
  collectTabCandidates,
  computeAutoScrollStep,
  computeDragSnapshot,
  isStructuralDragStateEqual,
} from './tabDragMath';
import { computeTabMoveTarget, dispatchTabDrop, moveTabByOffset } from './tabDragDrop';

export {
  computeTabMoveTarget,
  getTabDragTransformStyle,
  moveTabByOffset,
  resolveTabDropTarget,
  shouldTearOffTab,
  type ActiveTabDragState,
  type StripBounds,
  type TabCandidateRect,
  type TabDropTarget,
};

interface UseTabDragOptions {
  orientation: 'horizontal' | 'vertical';
  stripRef: React.RefObject<HTMLElement | null>;
  totalWindowTabCount: number;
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
  onStartWindowDrag: (tabId?: string) => void;
  onDragHoverChange?: (active: boolean) => void;
}

export function useTabDrag({
  orientation,
  stripRef,
  totalWindowTabCount,
  onReorder,
  onDropOnGroup,
  onDetachToWindow,
  onStartWindowDrag,
  onDragHoverChange,
}: UseTabDragOptions) {
  const [dragState, setDragState] = useState<ActiveTabDragState | null>(null);
  const cleanupRef = useRef<(() => void) | null>(null);
  const lastDragEndedAtRef = useRef<number>(0);

  const totalCountRef = useRef(totalWindowTabCount);
  const onReorderRef = useRef(onReorder);
  const onDropOnGroupRef = useRef(onDropOnGroup);
  const onDetachRef = useRef(onDetachToWindow);
  const onStartWindowDragRef = useRef(onStartWindowDrag);
  const onDragHoverChangeRef = useRef(onDragHoverChange);

  useLayoutEffect(() => {
    totalCountRef.current = totalWindowTabCount;
    onReorderRef.current = onReorder;
    onDropOnGroupRef.current = onDropOnGroup;
    onDetachRef.current = onDetachToWindow;
    onStartWindowDragRef.current = onStartWindowDrag;
    onDragHoverChangeRef.current = onDragHoverChange;
  });

  useEffect(() => {
    return () => {
      cleanupRef.current?.();
      cleanupRef.current = null;
    };
  }, []);

  const moveTabByOffsetBound = useCallback(
    (tabs: readonly Pick<Tab, 'id' | 'isPinned'>[], tabId: string, offset: number): boolean =>
      moveTabByOffset(tabs, tabId, offset, onReorderRef.current),
    []
  );

  const handleTabPointerDown = useCallback(
    (e: React.PointerEvent<HTMLElement>, tab: Tab) => {
      if (e.button !== 0) return;
      const target = e.target as HTMLElement | null;
      if (target?.closest('.tab-action-btn, button:not([role="tab"])')) return;

      cleanupRef.current?.();

      const startX = e.clientX;
      const startY = e.clientY;
      const sourceEl = e.currentTarget;
      const initialRect = sourceEl.getBoundingClientRect();
      const draggedSize =
        orientation === 'horizontal'
          ? Math.max(36, initialRect.width || 120)
          : Math.max(28, initialRect.height || 36);
      const initialScrollOffset = stripRef.current
        ? orientation === 'horizontal'
          ? stripRef.current.scrollLeft
          : stripRef.current.scrollTop
        : 0;

      const pointerId = e.pointerId;
      let active = false;
      let latestState: ActiveTabDragState | null = null;
      let prevUserSelect = '';
      let rafId = 0;
      let autoScrollRafId = 0;
      let lastClientX = startX;
      let lastClientY = startY;
      let pendingEv: PointerEvent | null = null;
      let lastHoverSent = false;
      let lastHoverSentAt = 0;
      let lastDetaching = false;
      let baselineCandidates: TabCandidateRect[] | null = null;
      let baselineGroupZones: GroupDropZoneRect[] | null = null;
      let baselineScrollOffset = initialScrollOffset;
      let baselineTabCount = totalCountRef.current;
      let lastTargetGroupId: string | null = null;
      let lastDirectUngroupedHit = false;

      const getScrollOffset = () => {
        const el = stripRef.current;
        if (!el) return 0;
        return orientation === 'horizontal' ? el.scrollLeft : el.scrollTop;
      };

      const ensureBaseline = (scrollDelta: number) => {
        if (baselineCandidates !== null && totalCountRef.current !== baselineTabCount) {
          baselineCandidates = null;
          baselineGroupZones = null;
        }
        let effectiveScrollDelta = scrollDelta;
        if (!baselineCandidates) {
          baselineTabCount = totalCountRef.current;
          baselineScrollOffset = getScrollOffset();
          baselineCandidates = collectTabCandidates(stripRef.current, orientation);
          baselineGroupZones = collectGroupDropZones(stripRef.current);
          effectiveScrollDelta = 0;
        } else if (!baselineGroupZones) {
          baselineGroupZones = collectGroupDropZones(stripRef.current);
        }
        return {
          candidates: adjustCandidatesForScroll(
            baselineCandidates,
            orientation,
            effectiveScrollDelta
          ),
          groupZones: adjustGroupZonesForScroll(
            baselineGroupZones,
            orientation,
            effectiveScrollDelta
          ),
        };
      };

      const stopAutoScroll = () => {
        if (autoScrollRafId) {
          window.cancelAnimationFrame(autoScrollRafId);
          autoScrollRafId = 0;
        }
      };

      const updateDragSnapshot = (cx: number, cy: number, isDetaching: boolean) => {
        const currentScrollOffset = getScrollOffset();
        const baselineDelta = currentScrollOffset - baselineScrollOffset;
        const pointerScrollDelta = currentScrollOffset - initialScrollOffset;
        const adjusted = isDetaching
          ? { candidates: [] as TabCandidateRect[], groupZones: [] as GroupDropZoneRect[] }
          : ensureBaseline(baselineDelta);

        const computed = computeDragSnapshot({
          tab,
          orientation,
          startX,
          startY,
          cx,
          cy,
          draggedSize,
          isDetaching,
          pointerScrollDelta,
          candidates: adjusted.candidates,
          groupZones: tab.isPinned ? [] : adjusted.groupZones,
        });
        lastTargetGroupId = computed.targetGroupId;
        lastDirectUngroupedHit = computed.directUngroupedHit;

        const prevState = latestState;
        latestState = computed.state;
        // Drive active drag transform via CSS custom properties/ref to avoid 60fps React re-renders.
        applyActiveDragCssVars(sourceEl, computed.state, orientation);
        if (!isStructuralDragStateEqual(prevState, computed.state)) {
          setDragState(computed.state);
        }
        if (isDetaching || lastDetaching) {
          window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
        }
        lastDetaching = isDetaching;
      };

      const stepAutoScroll = () => {
        autoScrollRafId = 0;
        const stripEl = stripRef.current;
        if (!active || !stripEl || lastDetaching) return;
        const { dx, dy } = computeAutoScrollStep({
          stripEl,
          orientation,
          isDetaching: false,
          lastClientX,
          lastClientY,
        });
        if (dx === 0 && dy === 0) return;
        const beforeLeft = stripEl.scrollLeft;
        const beforeTop = stripEl.scrollTop;
        if (dx !== 0) stripEl.scrollLeft += dx;
        if (dy !== 0) stripEl.scrollTop += dy;
        if (stripEl.scrollLeft !== beforeLeft || stripEl.scrollTop !== beforeTop) {
          updateDragSnapshot(lastClientX, lastClientY, false);
          autoScrollRafId = window.requestAnimationFrame(stepAutoScroll);
        }
      };

      const cleanup = () => {
        const wasActive = active;
        const wasDetaching = lastDetaching;
        active = false;
        latestState = null;
        lastDetaching = false;
        lastHoverSentAt = 0;
        baselineCandidates = null;
        baselineGroupZones = null;
        lastTargetGroupId = null;
        lastDirectUngroupedHit = false;
        if (rafId) {
          window.cancelAnimationFrame(rafId);
          rafId = 0;
        }
        stopAutoScroll();
        pendingEv = null;
        window.removeEventListener('pointermove', onPointerMove, true);
        window.removeEventListener('pointerup', onPointerUp, true);
        window.removeEventListener('pointercancel', onCancel, true);
        window.removeEventListener('keydown', onKeyDown, true);
        window.removeEventListener('blur', onCancel);
        document.removeEventListener('visibilitychange', onVisibilityChange);
        clearActiveDragCssVars(sourceEl);
        if (wasActive) {
          try {
            if (sourceEl.hasPointerCapture?.(pointerId)) {
              sourceEl.releasePointerCapture(pointerId);
            }
          } catch (err) {
            logIgnoredError('useTabDrag.releasePointerCapture', err);
          }
          if (lastHoverSent) {
            lastHoverSent = false;
            onDragHoverChangeRef.current?.(false);
          }
          document.body.style.userSelect = prevUserSelect;
          lastDragEndedAtRef.current = Date.now();
          setDragState(null);
          if (wasDetaching) {
            window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
          }
        } else {
          setDragState(null);
        }
        if (cleanupRef.current === cleanup) {
          cleanupRef.current = null;
        }
      };

      const onCancel = (ev?: Event) => {
        if (ev && 'pointerId' in ev && (ev as PointerEvent).pointerId !== pointerId) {
          return;
        }
        cleanup();
      };

      const onVisibilityChange = () => {
        if (document.hidden) {
          cleanup();
        }
      };

      const onKeyDown = (ev: KeyboardEvent) => {
        if (ev.key === 'Escape') {
          ev.preventDefault();
          ev.stopPropagation();
          cleanup();
        }
      };

      const processPointerMove = (ev: PointerEvent) => {
        if ((ev.buttons & 1) !== 1) {
          cleanup();
          return;
        }
        const dist = Math.hypot(ev.clientX - startX, ev.clientY - startY);
        if (!active) {
          if (dist < DRAG_ACTIVATION_PX) return;
          if (totalCountRef.current <= 1) {
            cleanup();
            onStartWindowDragRef.current(tab.id);
            return;
          }
          active = true;
          baselineScrollOffset = getScrollOffset();
          baselineTabCount = totalCountRef.current;
          baselineCandidates = collectTabCandidates(stripRef.current, orientation);
          baselineGroupZones = collectGroupDropZones(stripRef.current);
          try {
            sourceEl.setPointerCapture?.(pointerId);
          } catch (err) {
            logIgnoredError('useTabDrag.setPointerCapture', err);
          }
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
          onStartWindowDragRef.current(tab.id);
          return;
        }

        const now = Date.now();
        if (isDetaching) {
          if (!lastHoverSent || now - lastHoverSentAt >= 40) {
            lastHoverSent = true;
            lastHoverSentAt = now;
            onDragHoverChangeRef.current?.(true);
          }
        } else if (lastHoverSent) {
          lastHoverSent = false;
          lastHoverSentAt = 0;
          onDragHoverChangeRef.current?.(false);
        }

        lastClientX = ev.clientX;
        lastClientY = ev.clientY;
        updateDragSnapshot(ev.clientX, ev.clientY, isDetaching);

        const { dx: needScrollX, dy: needScrollY } = computeAutoScrollStep({
          stripEl,
          orientation,
          isDetaching,
          lastClientX,
          lastClientY,
          knownStripRect: stripRect,
        });
        if (needScrollX !== 0 || needScrollY !== 0) {
          if (!autoScrollRafId) {
            autoScrollRafId = window.requestAnimationFrame(stepAutoScroll);
          }
        } else {
          stopAutoScroll();
        }
      };

      const onPointerMove = (ev: PointerEvent) => {
        if (ev.pointerId !== pointerId) return;
        pendingEv = ev;
        if (!active) {
          processPointerMove(ev);
          pendingEv = null;
          return;
        }
        if (!rafId) {
          rafId = window.requestAnimationFrame(() => {
            rafId = 0;
            const latest = pendingEv;
            pendingEv = null;
            if (latest) {
              processPointerMove(latest);
            }
          });
        }
      };

      const onPointerUp = (ev: PointerEvent) => {
        if (ev.pointerId !== pointerId) return;
        if (ev.button !== 0 && (ev.buttons & 1) === 1) return;
        if (pendingEv) {
          processPointerMove(pendingEv);
          pendingEv = null;
        }
        const wasActive = active;
        const finalState = latestState;
        const finalTargetGroupId = lastTargetGroupId;
        const finalDirectUngroupedHit = lastDirectUngroupedHit;
        cleanup();
        if (!wasActive || !finalState) return;
        dispatchTabDrop({
          tab,
          finalState,
          finalTargetGroupId,
          finalDirectUngroupedHit,
          totalTabCount: totalCountRef.current,
          screenX: ev.screenX,
          screenY: ev.screenY,
          onReorder: onReorderRef.current,
          onDropOnGroup: onDropOnGroupRef.current,
          onDetachToWindow: onDetachRef.current,
        });
      };

      cleanupRef.current = cleanup;
      window.addEventListener('pointermove', onPointerMove, true);
      window.addEventListener('pointerup', onPointerUp, true);
      window.addEventListener('pointercancel', onCancel, true);
      window.addEventListener('keydown', onKeyDown, true);
      window.addEventListener('blur', onCancel);
      document.addEventListener('visibilitychange', onVisibilityChange);
    },
    [orientation, stripRef]
  );

  return {
    dragState,
    handleTabPointerDown,
    lastDragEndedAtRef,
    moveTabByOffset: moveTabByOffsetBound,
  };
}
