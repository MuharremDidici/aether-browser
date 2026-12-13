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
  const optionsRef = useRef({ onToggleMaximize, tabId, interactiveSelector, disabled });
  optionsRef.current = { onToggleMaximize, tabId, interactiveSelector, disabled };

  useEffect(() => {
    return () => {
      dragCleanupRef.current?.();
    };
  }, []);

  return useCallback((e: React.MouseEvent<HTMLElement>) => {
    const opts = optionsRef.current;
    if (opts.disabled || e.button !== 0) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest(opts.interactiveSelector)) return;

    if (e.detail === 2) {
      e.preventDefault();
      dragCleanupRef.current?.();
      dragCleanupRef.current = null;
      void opts.onToggleMaximize();
      return;
    }

    const startX = e.clientX;
    const startY = e.clientY;
    dragCleanupRef.current?.();

    const cleanup = () => {
      window.removeEventListener('mousemove', onMouseMove);
      window.removeEventListener('mouseup', cleanup);
      window.removeEventListener('blur', cleanup);
      if (dragCleanupRef.current === cleanup) {
        dragCleanupRef.current = null;
      }
    };

    const onMouseMove = (ev: MouseEvent) => {
      if ((ev.buttons & 1) !== 1) {
        cleanup();
        return;
      }
      if (Math.hypot(ev.clientX - startX, ev.clientY - startY) >= 4) {
        cleanup();
        startWindowDrag(optionsRef.current.tabId);
      }
    };

    dragCleanupRef.current = cleanup;
    window.addEventListener('mousemove', onMouseMove);
    window.addEventListener('mouseup', cleanup);
    window.addEventListener('blur', cleanup);
  }, []);
}
