import { useCallback, useEffect, useRef } from 'react';
import type React from 'react';
import { startWindowDrag } from '../services/aetherClient';

export const DEFAULT_DRAG_INTERACTIVE_SELECTOR =
  'button, a, input, select, textarea, form, [role="button"], [role="tab"], [data-tab-id], [data-no-drag="true"], .app-no-drag';

export interface UseWindowDragHandleOptions {
  onToggleMaximize: () => void | Promise<unknown>;
  tabId?: string;
  interactiveSelector?: string;
  disabled?: boolean;
}

/**
 * Centralizes native frameless window drag initiation (4px threshold),
 * double-click maximize/restore (`detail === 2`), and interactive-element guards.
 */
export function useWindowDragHandle({
  onToggleMaximize,
  tabId,
  interactiveSelector = DEFAULT_DRAG_INTERACTIVE_SELECTOR,
  disabled = false,
}: UseWindowDragHandleOptions): (e: React.MouseEvent<HTMLElement>) => void {
  const dragCleanupRef = useRef<(() => void) | null>(null);
  const lastClickRef = useRef<{ time: number; x: number; y: number } | null>(null);
  const optionsRef = useRef({ onToggleMaximize, tabId, interactiveSelector, disabled });
  optionsRef.current = { onToggleMaximize, tabId, interactiveSelector, disabled };

  useEffect(() => {
    return () => {
      dragCleanupRef.current?.();
      lastClickRef.current = null;
    };
  }, []);

  return useCallback((e: React.MouseEvent<HTMLElement>) => {
    const opts = optionsRef.current;
    if (opts.disabled || e.button !== 0) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest(opts.interactiveSelector)) return;

    const now = Date.now();
    const prev = lastClickRef.current;
    const isRapidSecondClick =
      prev !== null &&
      now - prev.time <= 450 &&
      Math.hypot(e.clientX - prev.x, e.clientY - prev.y) <= 8;
    const isDoubleClick =
      e.detail === 2 || (e.detail > 2 && e.detail % 2 === 0) || isRapidSecondClick;

    if (isDoubleClick) {
      e.preventDefault();
      lastClickRef.current = null;
      dragCleanupRef.current?.();
      dragCleanupRef.current = null;
      void opts.onToggleMaximize();
      return;
    }

    lastClickRef.current = { time: now, x: e.clientX, y: e.clientY };
    const startX = e.clientX;
    const startY = e.clientY;
    dragCleanupRef.current?.();

    const cleanup = () => {
      window.removeEventListener('mousemove', onMouseMove, true);
      window.removeEventListener('mouseup', cleanup, true);
      window.removeEventListener('pointercancel', cleanup, true);
      window.removeEventListener('blur', cleanup);
      document.removeEventListener('visibilitychange', onVisibilityChange);
      if (dragCleanupRef.current === cleanup) {
        dragCleanupRef.current = null;
      }
    };

    const onVisibilityChange = () => {
      if (document.hidden) {
        cleanup();
      }
    };

    const onMouseMove = (ev: MouseEvent) => {
      if ((ev.buttons & 1) !== 1) {
        cleanup();
        return;
      }
      if (Math.hypot(ev.clientX - startX, ev.clientY - startY) >= 4) {
        lastClickRef.current = null;
        cleanup();
        startWindowDrag(optionsRef.current.tabId);
      }
    };

    dragCleanupRef.current = cleanup;
    window.addEventListener('mousemove', onMouseMove, true);
    window.addEventListener('mouseup', cleanup, true);
    window.addEventListener('pointercancel', cleanup, true);
    window.addEventListener('blur', cleanup);
    document.addEventListener('visibilitychange', onVisibilityChange);
  }, []);
}
