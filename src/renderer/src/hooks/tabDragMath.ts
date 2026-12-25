import type { Tab } from '@shared/types';
import { logIgnoredError } from '../utils/logIgnoredError';
import {
  is2DGridLayout,
  is2DGridRect,
  resolveTabDropTarget,
  type ActiveTabDragState,
  type GroupDropZoneRect,
  type StripBounds,
  type TabCandidateRect,
  type TabDropTarget,
} from './tabDragUtils';

export function getElementTransformOffset(el: HTMLElement): { tx: number; ty: number } {
  if (typeof window === 'undefined' || typeof window.getComputedStyle !== 'function') {
    return { tx: 0, ty: 0 };
  }
  const transform = window.getComputedStyle(el).transform;
  if (!transform || transform === 'none') return { tx: 0, ty: 0 };
  if (typeof DOMMatrix !== 'undefined') {
    try {
      const m = new DOMMatrix(transform);
      return { tx: m.m41, ty: m.m42 };
    } catch (err) {
      logIgnoredError('tabDrag.parseTransformMatrix', err);
    }
  }
  const m2d = /^matrix\([^,]+,[^,]+,[^,]+,[^,]+,\s*([-\d.]+),\s*([-\d.]+)\)$/.exec(transform);
  if (m2d) {
    return { tx: Number(m2d[1]) || 0, ty: Number(m2d[2]) || 0 };
  }
  return { tx: 0, ty: 0 };
}

export function collectTabCandidates(
  container: HTMLElement | null,
  orientation: 'horizontal' | 'vertical'
): TabCandidateRect[] {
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
}

export function collectGroupDropZones(container: HTMLElement | null): GroupDropZoneRect[] {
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
}

export function adjustGroupZonesForScroll(
  zones: GroupDropZoneRect[],
  orientation: 'horizontal' | 'vertical',
  scrollDelta: number
): GroupDropZoneRect[] {
  if (scrollDelta === 0) return zones;
  return zones.map((z) =>
    orientation === 'horizontal'
      ? { ...z, left: z.left - scrollDelta, right: z.right - scrollDelta }
      : { ...z, top: z.top - scrollDelta, bottom: z.bottom - scrollDelta }
  );
}

export function adjustCandidatesForScroll(
  candidates: TabCandidateRect[],
  orientation: 'horizontal' | 'vertical',
  scrollDelta: number
): TabCandidateRect[] {
  if (scrollDelta === 0) return candidates;
  return candidates.map((c) =>
    orientation === 'horizontal'
      ? {
          ...c,
          start: c.start - scrollDelta,
          end: c.end - scrollDelta,
          left: typeof c.left === 'number' ? c.left - scrollDelta : c.left,
          right: typeof c.right === 'number' ? c.right - scrollDelta : c.right,
        }
      : {
          ...c,
          start: c.start - scrollDelta,
          end: c.end - scrollDelta,
          top: typeof c.top === 'number' ? c.top - scrollDelta : c.top,
          bottom: typeof c.bottom === 'number' ? c.bottom - scrollDelta : c.bottom,
        }
  );
}

export function computeAutoScrollStep(params: {
  stripEl: HTMLElement | null;
  orientation: 'horizontal' | 'vertical';
  isDetaching: boolean;
  lastClientX: number;
  lastClientY: number;
  knownStripRect?: StripBounds;
}): { dx: number; dy: number } {
  const { stripEl, orientation, isDetaching, lastClientX, lastClientY, knownStripRect } = params;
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
}

export function computeGridSlotOffsets(
  matching: TabCandidateRect[],
  draggedIndex: number,
  targetIndex: number
): Record<string, { dx: number; dy: number }> {
  const offsets: Record<string, { dx: number; dy: number }> = {};
  if (draggedIndex < targetIndex) {
    for (let i = draggedIndex + 1; i <= targetIndex && i < matching.length; i += 1) {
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
        offsets[cur.tabId] = { dx: dst.left - cur.left, dy: dst.top - cur.top };
      }
    }
  } else if (draggedIndex > targetIndex) {
    for (let i = targetIndex; i < draggedIndex && i + 1 < matching.length; i += 1) {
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
        offsets[cur.tabId] = { dx: dst.left - cur.left, dy: dst.top - cur.top };
      }
    }
  }
  return offsets;
}

export interface ComputedDragSnapshot {
  state: ActiveTabDragState;
  targetGroupId: string | null;
  directUngroupedHit: boolean;
}

export function computeDragSnapshot(params: {
  tab: Tab;
  orientation: 'horizontal' | 'vertical';
  startX: number;
  startY: number;
  cx: number;
  cy: number;
  draggedSize: number;
  isDetaching: boolean;
  pointerScrollDelta: number;
  candidates: TabCandidateRect[];
  groupZones: GroupDropZoneRect[];
}): ComputedDragSnapshot {
  const {
    tab,
    orientation,
    startX,
    startY,
    cx,
    cy,
    draggedSize,
    isDetaching,
    pointerScrollDelta,
    candidates,
    groupZones,
  } = params;

  const matching = candidates.filter((c) => c.isPinned === tab.isPinned);
  const is2DGrid = is2DGridLayout(matching);
  const draggedIndex = matching.findIndex((c) => c.tabId === tab.id);

  const hitZone =
    !isDetaching && !tab.isPinned
      ? groupZones.find((z) => cx >= z.left && cx <= z.right && cy >= z.top && cy <= z.bottom) ??
        null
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
  const targetGroupId = resolvedTargetCand?.groupId ?? null;
  const directUngroupedHit =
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
      targetIndex =
        draggedIndex < hoveredIdx
          ? dropTarget.placeAfter
            ? hoveredIdx
            : hoveredIdx - 1
          : dropTarget.placeAfter
            ? hoveredIdx + 1
            : hoveredIdx;
    }
  }

  const gridSlotOffsets =
    is2DGrid && !isDetaching && draggedIndex !== -1 && targetIndex !== -1
      ? computeGridSlotOffsets(matching, draggedIndex, targetIndex)
      : undefined;

  const rawDeltaX = cx - startX + (orientation === 'horizontal' ? pointerScrollDelta : 0);
  const rawDeltaY = cy - startY + (orientation === 'vertical' ? pointerScrollDelta : 0);

  return {
    state: {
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
    },
    targetGroupId,
    directUngroupedHit,
  };
}

export function isStructuralDragStateEqual(
  prev: ActiveTabDragState | null,
  next: ActiveTabDragState
): boolean {
  if (!prev) return false;
  if (
    prev.tabId !== next.tabId ||
    prev.isDetaching !== next.isDetaching ||
    prev.draggedIndex !== next.draggedIndex ||
    prev.targetIndex !== next.targetIndex ||
    prev.hoveredGroupId !== next.hoveredGroupId ||
    prev.is2DGrid !== next.is2DGrid ||
    prev.draggedSize !== next.draggedSize
  ) {
    return false;
  }
  const prevTarget = prev.dropTarget;
  const nextTarget = next.dropTarget;
  if (prevTarget?.targetTabId !== nextTarget?.targetTabId) return false;
  if (prevTarget?.placeAfter !== nextTarget?.placeAfter) return false;
  const prevOffsets = prev.gridSlotOffsets;
  const nextOffsets = next.gridSlotOffsets;
  if (prevOffsets === nextOffsets) return true;
  if (!prevOffsets || !nextOffsets) return false;
  const prevKeys = Object.keys(prevOffsets);
  const nextKeys = Object.keys(nextOffsets);
  if (prevKeys.length !== nextKeys.length) return false;
  for (const key of prevKeys) {
    if (prevOffsets[key]?.dx !== nextOffsets[key]?.dx) return false;
    if (prevOffsets[key]?.dy !== nextOffsets[key]?.dy) return false;
  }
  return true;
}

export function applyActiveDragCssVars(
  sourceEl: HTMLElement,
  state: ActiveTabDragState,
  orientation: 'horizontal' | 'vertical'
): void {
  if (state.isDetaching) {
    sourceEl.style.removeProperty('--tab-drag-x');
    sourceEl.style.removeProperty('--tab-drag-y');
    sourceEl.style.transform = 'scale(0.84)';
    sourceEl.style.opacity = '0';
    return;
  }
  const tx = Math.round(state.is2DGrid || orientation === 'horizontal' ? state.deltaX : 0);
  const ty = Math.round(state.is2DGrid || orientation === 'vertical' ? state.deltaY : 0);
  sourceEl.style.setProperty('--tab-drag-x', `${tx}px`);
  sourceEl.style.setProperty('--tab-drag-y', `${ty}px`);
  sourceEl.style.transform = `translate3d(${tx}px, ${ty}px, 0) scale(1.02)`;
  sourceEl.style.opacity = '';
}

export function clearActiveDragCssVars(sourceEl: HTMLElement): void {
  sourceEl.style.removeProperty('--tab-drag-x');
  sourceEl.style.removeProperty('--tab-drag-y');
  sourceEl.style.transform = '';
  sourceEl.style.opacity = '';
}
