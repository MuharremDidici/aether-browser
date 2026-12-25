import { useEffect, useRef, useState } from 'react';
import type React from 'react';
import {
  loadSavedVerticalWidth,
  MAX_VERTICAL_WIDTH,
  MIN_VERTICAL_WIDTH,
  persistVerticalWidth,
} from './types';

interface UseVerticalTabResizeOptions {
  verticalTabsCollapsed: boolean;
  onResizeCommitted: () => void;
}

export function useVerticalTabResize({
  verticalTabsCollapsed,
  onResizeCommitted,
}: UseVerticalTabResizeOptions) {
  const [widthPx, setWidthPx] = useState<number>(() => loadSavedVerticalWidth());
  const [isResizing, setIsResizing] = useState(false);
  const resizeCleanupRef = useRef<(() => void) | null>(null);

  useEffect(() => () => resizeCleanupRef.current?.(), []);

  const handleResizePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || verticalTabsCollapsed) return;
    e.preventDefault();
    resizeCleanupRef.current?.();
    const startX = e.clientX;
    const startWidth = widthPx;
    const targetEl = e.currentTarget;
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
    const onMove = (ev: PointerEvent) => {
      const isRtl = typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
      const delta = isRtl ? startX - ev.clientX : ev.clientX - startX;
      const next = Math.max(
        MIN_VERTICAL_WIDTH,
        Math.min(MAX_VERTICAL_WIDTH, Math.round(startWidth + delta))
      );
      latestWidth = next;
      pendingWidth = next;
      if (rafId === null) {
        rafId = window.requestAnimationFrame(() => {
          rafId = null;
          setWidthPx(pendingWidth);
        });
      }
    };
    const cleanup = () => {
      if (rafId !== null) {
        window.cancelAnimationFrame(rafId);
        rafId = null;
      }
      setIsResizing(false);
      window.removeEventListener('pointermove', onMove, true);
      window.removeEventListener('pointerup', onUp, true);
      window.removeEventListener('pointercancel', onUp, true);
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
      setWidthPx(latestWidth);
      persistVerticalWidth(latestWidth);
      onResizeCommitted();
    };
    resizeCleanupRef.current = cleanup;
    window.addEventListener('pointermove', onMove, true);
    window.addEventListener('pointerup', onUp, true);
    window.addEventListener('pointercancel', onUp, true);
    window.addEventListener('blur', onUp);
  };

  return { widthPx, setWidthPx, isResizing, handleResizePointerDown };
}
