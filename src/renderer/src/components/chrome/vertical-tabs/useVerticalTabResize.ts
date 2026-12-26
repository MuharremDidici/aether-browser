import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type React from 'react';
import { LAYOUT_TOKENS } from '@shared/generatedTokens';
import {
  loadSavedVerticalWidth,
  MAX_VERTICAL_WIDTH,
  MIN_VERTICAL_WIDTH,
  persistVerticalWidth,
} from './types';

export const VERTICAL_RAIL_WIDTH_CSS_VAR = '--aether-rail-width';
const DEFAULT_INSET_THROTTLE_MS = 36;
const KEYBOARD_RESIZE_STEP_PX = 12;

export interface UseVerticalTabResizeOptions {
  verticalTabsCollapsed: boolean;
  onResizeCommitted: () => void;
  /** Optional container ref receiving `--aether-rail-width` directly during 60fps pointer drag. */
  containerRef?: React.RefObject<HTMLElement | null>;
  /** Optional throttled callback fired during drag without triggering React re-renders. */
  onResizeFrame?: (widthPx: number) => void;
  /** Throttle interval in ms for live `aether:sync-insets` dispatches during drag (default `36`). */
  insetThrottleMs?: number;
}

function clampVerticalWidth(width: number): number {
  return Math.max(MIN_VERTICAL_WIDTH, Math.min(MAX_VERTICAL_WIDTH, Math.round(width)));
}

function applyRailWidthCssVar(
  widthPx: number,
  containerEl: HTMLElement | null,
  syncInlineWidth: boolean
): void {
  const value = `${widthPx}px`;
  if (typeof document !== 'undefined' && document.documentElement) {
    document.documentElement.style.setProperty(VERTICAL_RAIL_WIDTH_CSS_VAR, value);
  }
  if (containerEl) {
    containerEl.style.setProperty(VERTICAL_RAIL_WIDTH_CSS_VAR, value);
    if (syncInlineWidth) {
      containerEl.style.width = value;
    }
  }
}

/**
 * 60fps vertical sidebar resize controller.
 * Mutates `--aether-rail-width` directly on the container and `:root` during pointer drags
 * (zero React state re-renders per frame), throttles `aether:sync-insets` IPC cleanly (~36ms),
 * and commits final `widthPx` to React state once on `pointerup` or keyboard commit.
 */
export function useVerticalTabResize({
  verticalTabsCollapsed,
  onResizeCommitted,
  containerRef,
  onResizeFrame,
  insetThrottleMs = DEFAULT_INSET_THROTTLE_MS,
}: UseVerticalTabResizeOptions) {
  const [widthPx, setWidthPx] = useState<number>(() => loadSavedVerticalWidth());
  const [isResizing, setIsResizing] = useState(false);
  const widthPxRef = useRef(widthPx);
  const resizeCleanupRef = useRef<(() => void) | null>(null);
  const onResizeCommittedRef = useRef(onResizeCommitted);
  const onResizeFrameRef = useRef(onResizeFrame);

  useLayoutEffect(() => {
    widthPxRef.current = widthPx;
    onResizeCommittedRef.current = onResizeCommitted;
    onResizeFrameRef.current = onResizeFrame;
  });

  useLayoutEffect(() => {
    const effectiveWidth = verticalTabsCollapsed
      ? LAYOUT_TOKENS.verticalRailCollapsedWidth
      : widthPx;
    applyRailWidthCssVar(effectiveWidth, containerRef?.current ?? null, false);
  }, [widthPx, verticalTabsCollapsed, containerRef]);

  useEffect(() => () => resizeCleanupRef.current?.(), []);

  const commitWidth = useCallback(
    (nextWidth: number) => {
      const clamped = clampVerticalWidth(nextWidth);
      widthPxRef.current = clamped;
      applyRailWidthCssVar(clamped, containerRef?.current ?? null, false);
      setWidthPx(clamped);
      persistVerticalWidth(clamped);
      onResizeCommittedRef.current();
    },
    [containerRef]
  );

  const handleResizeKeyDown = useCallback(
    (e: React.KeyboardEvent<HTMLElement>) => {
      if (verticalTabsCollapsed) return;
      const isRtl = typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
      const delta = isRtl ? -KEYBOARD_RESIZE_STEP_PX : KEYBOARD_RESIZE_STEP_PX;
      const current = widthPxRef.current;
      let nextWidth: number | null = null;
      if (e.key === 'ArrowLeft') {
        nextWidth = clampVerticalWidth(current - delta);
      } else if (e.key === 'ArrowRight') {
        nextWidth = clampVerticalWidth(current + delta);
      } else if (e.key === 'Home') {
        nextWidth = MIN_VERTICAL_WIDTH;
      } else if (e.key === 'End') {
        nextWidth = MAX_VERTICAL_WIDTH;
      }
      if (nextWidth === null) return;
      e.preventDefault();
      commitWidth(nextWidth);
    },
    [verticalTabsCollapsed, commitWidth]
  );

  const handleResizePointerDown = useCallback(
    (e: React.PointerEvent<HTMLDivElement>) => {
      if (e.button !== 0 || verticalTabsCollapsed) return;
      e.preventDefault();
      resizeCleanupRef.current?.();
      const startX = e.clientX;
      const startWidth = widthPxRef.current;
      const targetEl = e.currentTarget;
      const railEl = containerRef?.current ?? targetEl.closest<HTMLElement>('aside');
      const pointerId = e.pointerId;
      setIsResizing(true);
      try {
        targetEl.setPointerCapture(pointerId);
      } catch {
        // ignore synthetic events
      }

      let latestWidth = startWidth;
      let pendingWidth = startWidth;
      let rafId: number | null = null;
      let insetThrottleTimer: number | null = null;
      let lastInsetSyncAt = 0;

      const emitThrottledInsetSync = (nextWidth: number) => {
        const now = typeof performance !== 'undefined' ? performance.now() : Date.now();
        const elapsed = now - lastInsetSyncAt;
        const dispatch = () => {
          lastInsetSyncAt = typeof performance !== 'undefined' ? performance.now() : Date.now();
          if (typeof window !== 'undefined') {
            window.dispatchEvent(new CustomEvent('aether:sync-insets'));
          }
          onResizeFrameRef.current?.(latestWidth);
        };

        if (elapsed >= insetThrottleMs) {
          if (insetThrottleTimer !== null) {
            window.clearTimeout(insetThrottleTimer);
            insetThrottleTimer = null;
          }
          latestWidth = nextWidth;
          dispatch();
        } else if (insetThrottleTimer === null) {
          insetThrottleTimer = window.setTimeout(() => {
            insetThrottleTimer = null;
            dispatch();
          }, Math.max(0, insetThrottleMs - elapsed));
        }
      };

      const onMove = (ev: PointerEvent) => {
        const isRtl = typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
        const delta = isRtl ? startX - ev.clientX : ev.clientX - startX;
        const next = clampVerticalWidth(startWidth + delta);
        if (next === pendingWidth) return;
        latestWidth = next;
        pendingWidth = next;
        if (rafId === null) {
          rafId = window.requestAnimationFrame(() => {
            rafId = null;
            applyRailWidthCssVar(pendingWidth, railEl, true);
            targetEl.setAttribute('aria-valuenow', String(pendingWidth));
            emitThrottledInsetSync(pendingWidth);
          });
        }
      };

      const cleanup = () => {
        if (rafId !== null) {
          window.cancelAnimationFrame(rafId);
          rafId = null;
        }
        if (insetThrottleTimer !== null) {
          window.clearTimeout(insetThrottleTimer);
          insetThrottleTimer = null;
        }
        setIsResizing(false);
        window.removeEventListener('pointermove', onMove, true);
        window.removeEventListener('pointerup', onUp, true);
        window.removeEventListener('pointercancel', onCancel, true);
        window.removeEventListener('blur', onUp);
        try {
          if (targetEl.hasPointerCapture?.(pointerId)) {
            targetEl.releasePointerCapture(pointerId);
          }
        } catch {
          // ignore
        }
        if (resizeCleanupRef.current === cleanup) {
          resizeCleanupRef.current = null;
        }
      };

      const onUp = () => {
        cleanup();
        widthPxRef.current = latestWidth;
        applyRailWidthCssVar(latestWidth, railEl, true);
        targetEl.setAttribute('aria-valuenow', String(latestWidth));
        setWidthPx(latestWidth);
        persistVerticalWidth(latestWidth);
        onResizeCommittedRef.current();
      };

      const onCancel = () => {
        cleanup();
        widthPxRef.current = startWidth;
        applyRailWidthCssVar(startWidth, railEl, true);
        targetEl.setAttribute('aria-valuenow', String(startWidth));
        if (typeof window !== 'undefined') {
          window.dispatchEvent(new CustomEvent('aether:sync-insets'));
        }
      };

      resizeCleanupRef.current = cleanup;
      window.addEventListener('pointermove', onMove, true);
      window.addEventListener('pointerup', onUp, true);
      window.addEventListener('pointercancel', onCancel, true);
      window.addEventListener('blur', onUp);
    },
    [verticalTabsCollapsed, containerRef, insetThrottleMs]
  );

  return {
    widthPx,
    setWidthPx,
    isResizing,
    commitWidth,
    handleResizePointerDown,
    handleResizeKeyDown,
    railWidthCssVar: VERTICAL_RAIL_WIDTH_CSS_VAR,
  };
}
