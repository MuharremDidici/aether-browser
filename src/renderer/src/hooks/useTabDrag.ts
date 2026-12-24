import { useCallback, useEffect, useRef, useState } from 'react';
import type React from 'react';
import type { Tab } from '@shared/types';
import {
  DRAG_ACTIVATION_PX,
  getTabDragTransformStyle,
  is2DGridLayout,
  is2DGridRect,
  resolveTabDropTarget,
  shouldTearOffTab,
  type ActiveTabDragState,
  type GroupDropZoneRect,
  type StripBounds,
  type TabCandidateRect,
  type TabDropTarget,
} from './tabDragUtils';

export {
  getTabDragTransformStyle,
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
  totalCountRef.current = totalWindowTabCount;
  const onReorderRef = useRef(onReorder);
  onReorderRef.current = onReorder;
  const onDropOnGroupRef = useRef(onDropOnGroup);
  onDropOnGroupRef.current = onDropOnGroup;
  const onDetachRef = useRef(onDetachToWindow);
  onDetachRef.current = onDetachToWindow;
  const onStartWindowDragRef = useRef(onStartWindowDrag);
  onStartWindowDragRef.current = onStartWindowDrag;
  const onDragHoverChangeRef = useRef(onDragHoverChange);
  onDragHoverChangeRef.current = onDragHoverChange;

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
      const initialScrollOffset =
        stripRef.current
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

      const getElementTransformOffset = (el: HTMLElement): { tx: number; ty: number } => {
        if (typeof window === 'undefined' || typeof window.getComputedStyle !== 'function') {
          return { tx: 0, ty: 0 };
        }
        const transform = window.getComputedStyle(el).transform;
        if (!transform || transform === 'none') return { tx: 0, ty: 0 };
        if (typeof DOMMatrix !== 'undefined') {
          try {
            const m = new DOMMatrix(transform);
            return { tx: m.m41, ty: m.m42 };
          } catch {
            // fallback regex below
          }
        }
        const m2d = /^matrix\([^,]+,[^,]+,[^,]+,[^,]+,\s*([-\d.]+),\s*([-\d.]+)\)$/.exec(transform);
        if (m2d) {
          return { tx: Number(m2d[1]) || 0, ty: Number(m2d[2]) || 0 };
        }
        return { tx: 0, ty: 0 };
      };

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
          const { tx, ty } = getElementTransformOffset(el);
          const left = r.left - tx;
          const right = r.right - tx;
          const top = r.top - ty;
          const bottom = r.bottom - ty;
          const start = orientation === 'horizontal' ? left : top;
          const end = orientation === 'horizontal' ? right : bottom;
          if (end - start <= 0) return;
          const groupAncestor = el.closest<HTMLElement>('[data-group-drop-id]');
          const resolvedGroupId =
            (groupAncestor && container.contains(groupAncestor)
              ? groupAncestor.dataset.groupDropId
              : null) ||
            el.dataset.tabGroupId ||
            null;
          list.push({
            tabId: tid,
            isPinned: el.dataset.tabPinned === 'true',
            start,
            end,
            left,
            right,
            top,
            bottom,
            groupId: resolvedGroupId,
          });
        });
        return list;
      };

      const collectGroupZones = (): GroupDropZoneRect[] => {
        const container = stripRef.current;
        if (!container) return [];
        const nodes = container.querySelectorAll<HTMLElement>('[data-group-drop-id]');
        const zones: GroupDropZoneRect[] = [];
        nodes.forEach((el) => {
          const gid = el.dataset.groupDropId;
          if (!gid) return;
          const r = el.getBoundingClientRect();
          if (r.width <= 0 || r.height <= 0) return;
          const { tx, ty } = getElementTransformOffset(el);
          zones.push({
            groupId: gid,
            left: r.left - tx,
            right: r.right - tx,
            top: r.top - ty,
            bottom: r.bottom - ty,
          });
        });
        return zones;
      };

      const getAdjustedGroupZones = (scrollDelta: number): GroupDropZoneRect[] => {
        if (baselineGroupZones !== null && totalCountRef.current !== baselineTabCount) {
          baselineGroupZones = null;
        }
        let effectiveScrollDelta = scrollDelta;
        if (!baselineGroupZones) {
          baselineGroupZones = collectGroupZones();
          effectiveScrollDelta = 0;
        }
        const base = baselineGroupZones;
        if (effectiveScrollDelta === 0) return base;
        return base.map((z) =>
          orientation === 'horizontal'
            ? {
                ...z,
                left: z.left - effectiveScrollDelta,
                right: z.right - effectiveScrollDelta,
              }
            : {
                ...z,
                top: z.top - effectiveScrollDelta,
                bottom: z.bottom - effectiveScrollDelta,
              }
        );
      };

      const getAdjustedCandidates = (scrollDelta: number): TabCandidateRect[] => {
        if (baselineCandidates !== null && totalCountRef.current !== baselineTabCount) {
          baselineCandidates = null;
          baselineGroupZones = null;
        }
        let effectiveScrollDelta = scrollDelta;
        if (!baselineCandidates) {
          baselineTabCount = totalCountRef.current;
          baselineScrollOffset = stripRef.current
            ? orientation === 'horizontal'
              ? stripRef.current.scrollLeft
              : stripRef.current.scrollTop
            : 0;
          baselineCandidates = collectCandidates();
          baselineGroupZones = collectGroupZones();
          effectiveScrollDelta = 0;
        }
        const base = baselineCandidates;
        if (effectiveScrollDelta === 0) return base;
        return base.map((c) =>
          orientation === 'horizontal'
            ? {
                ...c,
                start: c.start - effectiveScrollDelta,
                end: c.end - effectiveScrollDelta,
                left: typeof c.left === 'number' ? c.left - effectiveScrollDelta : c.left,
                right: typeof c.right === 'number' ? c.right - effectiveScrollDelta : c.right,
              }
            : {
                ...c,
                start: c.start - effectiveScrollDelta,
                end: c.end - effectiveScrollDelta,
                top: typeof c.top === 'number' ? c.top - effectiveScrollDelta : c.top,
                bottom: typeof c.bottom === 'number' ? c.bottom - effectiveScrollDelta : c.bottom,
              }
        );
      };

      const stopAutoScroll = () => {
        if (autoScrollRafId) {
          window.cancelAnimationFrame(autoScrollRafId);
          autoScrollRafId = 0;
        }
      };

      const computeAutoScrollStep = (
        isDetaching: boolean,
        knownStripRect?: StripBounds
      ): { dx: number; dy: number } => {
        const stripEl = stripRef.current;
        if (isDetaching || !stripEl) return { dx: 0, dy: 0 };
        const stripRect = knownStripRect ?? stripEl.getBoundingClientRect();
        const edgePx = 36;
        if (orientation === 'horizontal' && stripEl.scrollWidth > stripEl.clientWidth) {
          if (lastClientX < stripRect.left + edgePx) {
            const ratio = Math.min(1, (stripRect.left + edgePx - lastClientX) / edgePx);
            return { dx: -Math.max(3, Math.round(ratio * 14)), dy: 0 };
          }
          if (lastClientX > stripRect.right - edgePx) {
            const ratio = Math.min(1, (lastClientX - (stripRect.right - edgePx)) / edgePx);
            return { dx: Math.max(3, Math.round(ratio * 14)), dy: 0 };
          }
        } else if (orientation === 'vertical' && stripEl.scrollHeight > stripEl.clientHeight) {
          if (lastClientY < stripRect.top + edgePx) {
            const ratio = Math.min(1, (stripRect.top + edgePx - lastClientY) / edgePx);
            return { dx: 0, dy: -Math.max(3, Math.round(ratio * 14)) };
          }
          if (lastClientY > stripRect.bottom - edgePx) {
            const ratio = Math.min(1, (lastClientY - (stripRect.bottom - edgePx)) / edgePx);
            return { dx: 0, dy: Math.max(3, Math.round(ratio * 14)) };
          }
        }
        return { dx: 0, dy: 0 };
      };

      const updateDragSnapshot = (cx: number, cy: number, isDetaching: boolean) => {
        const stripEl = stripRef.current;
        const currentScrollOffset = stripEl
          ? orientation === 'horizontal'
            ? stripEl.scrollLeft
            : stripEl.scrollTop
          : 0;
        const baselineDelta = currentScrollOffset - baselineScrollOffset;
        const pointerScrollDelta = currentScrollOffset - initialScrollOffset;

        const candidates = isDetaching ? [] : getAdjustedCandidates(baselineDelta);
        const matching = candidates.filter((c) => c.isPinned === tab.isPinned);
        const is2DGrid = is2DGridLayout(matching);
        const draggedIndex = matching.findIndex((c) => c.tabId === tab.id);

        const groupZones =
          isDetaching || tab.isPinned ? [] : getAdjustedGroupZones(baselineDelta);
        const hitZone =
          !isDetaching && !tab.isPinned
            ? groupZones.find(
                (z) => cx >= z.left && cx <= z.right && cy >= z.top && cy <= z.bottom
              ) ?? null
            : null;
        const hoveredGroupId = hitZone?.groupId ?? null;

        const rawDropTarget = isDetaching
          ? null
          : resolveTabDropTarget({
              pointerPos: orientation === 'horizontal' ? cx : cy,
              pointerX: cx,
              pointerY: cy,
              candidates,
              draggedTabId: tab.id,
              draggedIsPinned: tab.isPinned,
            });

        let dropTarget: TabDropTarget | null = rawDropTarget;
        if (!isDetaching && !tab.isPinned && hoveredGroupId !== null) {
          const groupMembers = matching.filter((c) => c.groupId === hoveredGroupId);
          if (groupMembers.length === 0) {
            // Collapsed group drop: suppress unrelated sibling reorder indicators
            dropTarget = null;
          } else {
            const rawTargetCand = rawDropTarget
              ? matching.find((c) => c.tabId === rawDropTarget.targetTabId)
              : undefined;
            if (rawTargetCand?.groupId !== hoveredGroupId) {
              const pointerPos = orientation === 'horizontal' ? cx : cy;
              const firstMember = groupMembers[0];
              const lastMember = groupMembers[groupMembers.length - 1];
              let snapped: TabDropTarget | null = null;
              if (firstMember && lastMember) {
                const firstMid = (firstMember.start + firstMember.end) / 2;
                const lastMid = (lastMember.start + lastMember.end) / 2;
                if (pointerPos <= firstMid) {
                  snapped = { targetTabId: firstMember.tabId, placeAfter: false };
                } else if (pointerPos >= lastMid) {
                  snapped = { targetTabId: lastMember.tabId, placeAfter: true };
                }
              }
              if (snapped && snapped.targetTabId === tab.id) {
                snapped = null;
              } else if (snapped && draggedIndex !== -1) {
                const snappedTargetId = snapped.targetTabId;
                const si = matching.findIndex((c) => c.tabId === snappedTargetId);
                if (
                  (si === draggedIndex - 1 && snapped.placeAfter) ||
                  (si === draggedIndex + 1 && !snapped.placeAfter)
                ) {
                  snapped = null;
                }
              }
              dropTarget = snapped;
            }
          }
        }

        const resolvedTargetCand = dropTarget
          ? matching.find((c) => c.tabId === dropTarget.targetTabId)
          : undefined;
        lastTargetGroupId = resolvedTargetCand?.groupId ?? null;
        lastDirectUngroupedHit =
          !isDetaching &&
          !tab.isPinned &&
          hoveredGroupId === null &&
          matching.some(
            (c) =>
              c.tabId !== tab.id &&
              !c.groupId &&
              is2DGridRect(c) &&
              cx >= c.left &&
              cx <= c.right &&
              cy >= c.top &&
              cy <= c.bottom
          );

        let targetIndex = draggedIndex;
        if (dropTarget && draggedIndex !== -1) {
          const hoveredIdx = matching.findIndex((c) => c.tabId === dropTarget.targetTabId);
          if (hoveredIdx !== -1) {
            if (draggedIndex < hoveredIdx) {
              targetIndex = dropTarget.placeAfter ? hoveredIdx : hoveredIdx - 1;
            } else {
              targetIndex = dropTarget.placeAfter ? hoveredIdx + 1 : hoveredIdx;
            }
          }
        }

        let gridSlotOffsets: Record<string, { dx: number; dy: number }> | undefined;
        if (is2DGrid && !isDetaching && draggedIndex !== -1 && targetIndex !== -1) {
          gridSlotOffsets = {};
          if (draggedIndex < targetIndex) {
            for (let i = draggedIndex + 1; i <= targetIndex && i < matching.length; i++) {
              const cur = matching[i];
              const dst = matching[i - 1];
              if (
                cur &&
                dst &&
                typeof cur.left === 'number' &&
                typeof cur.top === 'number' &&
                typeof dst.left === 'number' &&
                typeof dst.top === 'number'
              ) {
                gridSlotOffsets[cur.tabId] = { dx: dst.left - cur.left, dy: dst.top - cur.top };
              }
            }
          } else if (draggedIndex > targetIndex) {
            for (let i = targetIndex; i < draggedIndex && i + 1 < matching.length; i++) {
              const cur = matching[i];
              const dst = matching[i + 1];
              if (
                cur &&
                dst &&
                typeof cur.left === 'number' &&
                typeof cur.top === 'number' &&
                typeof dst.left === 'number' &&
                typeof dst.top === 'number'
              ) {
                gridSlotOffsets[cur.tabId] = { dx: dst.left - cur.left, dy: dst.top - cur.top };
              }
            }
          }
        }

        const rawDeltaX = cx - startX + (orientation === 'horizontal' ? pointerScrollDelta : 0);
        const rawDeltaY = cy - startY + (orientation === 'vertical' ? pointerScrollDelta : 0);

        const nextState: ActiveTabDragState = {
          tabId: tab.id,
          tab,
          clientX: cx,
          clientY: cy,
          deltaX: is2DGrid || orientation === 'horizontal' ? rawDeltaX : 0,
          deltaY: is2DGrid || orientation === 'vertical' ? rawDeltaY : 0,
          draggedSize,
          draggedIndex,
          targetIndex,
          isDetaching,
          dropTarget,
          hoveredGroupId,
          is2DGrid,
          gridSlotOffsets,
        };
        latestState = nextState;
        setDragState(nextState);
        if (isDetaching || lastDetaching) {
          window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
        }
        lastDetaching = isDetaching;
      };

      // Smooth continuous rAF edge auto-scroll reading fresh strip rect on each tick
      const stepAutoScroll = () => {
        autoScrollRafId = 0;
        const stripEl = stripRef.current;
        if (!active || !stripEl || lastDetaching) return;
        const { dx, dy } = computeAutoScrollStep(false);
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
        if (wasActive) {
          try {
            if (sourceEl.hasPointerCapture?.(pointerId)) {
              sourceEl.releasePointerCapture(pointerId);
            }
          } catch {
            // ignore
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
          baselineScrollOffset = stripRef.current
            ? orientation === 'horizontal'
              ? stripRef.current.scrollLeft
              : stripRef.current.scrollTop
            : 0;
          baselineTabCount = totalCountRef.current;
          baselineCandidates = collectCandidates();
          baselineGroupZones = collectGroupZones();
          try {
            sourceEl.setPointerCapture?.(pointerId);
          } catch {
            // ignore synthetic events without active pointer capture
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

        const { dx: needScrollX, dy: needScrollY } = computeAutoScrollStep(isDetaching, stripRect);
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
        if (finalState.isDetaching && totalCountRef.current > 1) {
          void onDetachRef.current(tab.id, {
            screenX: Math.round(ev.screenX),
            screenY: Math.round(ev.screenY),
          });
        } else if (!tab.isPinned && onDropOnGroupRef.current) {
          const hoveredGroupId = finalState.hoveredGroupId ?? null;
          const currentGroupId = tab.groupId ?? null;
          const hasDropTarget = Boolean(
            finalState.dropTarget && finalState.dropTarget.targetTabId !== tab.id
          );
          if (hoveredGroupId !== null && hoveredGroupId !== currentGroupId) {
            void onDropOnGroupRef.current(
              tab.id,
              hoveredGroupId,
              hasDropTarget ? finalState.dropTarget : null
            );
          } else if (hoveredGroupId === null && currentGroupId !== null) {
            if (hasDropTarget && finalState.dropTarget) {
              if (finalTargetGroupId === null) {
                void onDropOnGroupRef.current(tab.id, null, finalState.dropTarget);
              } else {
                void onReorderRef.current(
                  tab.id,
                  finalState.dropTarget.targetTabId,
                  finalState.dropTarget.placeAfter
                );
              }
            } else if (finalDirectUngroupedHit) {
              void onDropOnGroupRef.current(tab.id, null, null);
            }
          } else if (hasDropTarget && finalState.dropTarget) {
            void onReorderRef.current(
              tab.id,
              finalState.dropTarget.targetTabId,
              finalState.dropTarget.placeAfter
            );
          }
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
      document.addEventListener('visibilitychange', onVisibilityChange);
    },
    [orientation, stripRef]
  );

  return { dragState, handleTabPointerDown, lastDragEndedAtRef };
}
