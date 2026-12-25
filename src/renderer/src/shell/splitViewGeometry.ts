import { useCallback, useEffect, useRef } from 'react';
import type React from 'react';
import type { SplitLayoutPreset } from '@shared/types';
import { logIgnoredError } from '../utils/logIgnoredError';

export type SplitRatioKey = 'ratio' | 'secondaryRatio' | 'crossRatio';
export type SplitCssVarName = '--split-ratio' | '--split-r1' | '--split-r2' | '--split-rc';

export interface MultiPaneBox {
  paneIndex: number;
  style: React.CSSProperties;
}

export interface MultiPaneGutter {
  id: string;
  orientation: 'vertical' | 'horizontal';
  ratioKey: SplitRatioKey;
  cssVarName: SplitCssVarName;
  valueNow: number;
  minVal: number;
  maxVal: number;
  style: React.CSSProperties;
}

export function clampRatio(
  val: number | undefined,
  min: number,
  max: number,
  fallback: number
): number {
  if (typeof val !== 'number' || Number.isNaN(val)) return fallback;
  return Math.max(min, Math.min(max, val));
}

export function isDocumentRtl(): boolean {
  return typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
}

export function buildMultiPaneLayout(
  layout: SplitLayoutPreset,
  ratio: number,
  secondaryRatio: number | undefined,
  crossRatio: number | undefined
): { r1: number; r2: number; rc: number; boxes: MultiPaneBox[]; gutters: MultiPaneGutter[] } {
  const r1 = clampRatio(ratio, 0.2, 0.8, 0.5);
  const r2 = clampRatio(secondaryRatio, Math.min(0.85, r1 + 0.15), 0.85, Math.max(0.66, r1 + 0.2));
  const rc = clampRatio(crossRatio, 0.2, 0.8, 0.5);

  if (layout === 'rows-2') {
    return {
      r1,
      r2,
      rc,
      boxes: [
        { paneIndex: 0, style: { top: 0, insetInlineStart: 0, insetInlineEnd: 0, height: 'calc((100% - 6px) * var(--split-r1))' } },
        { paneIndex: 1, style: { top: 'calc((100% - 6px) * var(--split-r1) + 6px)', bottom: 0, insetInlineStart: 0, insetInlineEnd: 0 } },
      ],
      gutters: [
        {
          id: 'gutter-rows-2',
          orientation: 'horizontal',
          ratioKey: 'ratio',
          cssVarName: '--split-r1',
          valueNow: r1,
          minVal: 0.2,
          maxVal: 0.8,
          style: { top: 'calc((100% - 6px) * var(--split-r1))', insetInlineStart: 0, insetInlineEnd: 0, height: '6px' },
        },
      ],
    };
  }

  if (layout === 'cols-3') {
    return {
      r1,
      r2,
      rc,
      boxes: [
        { paneIndex: 0, style: { top: 0, bottom: 0, insetInlineStart: 0, width: 'calc((100% - 12px) * var(--split-r1))' } },
        { paneIndex: 1, style: { top: 0, bottom: 0, insetInlineStart: 'calc((100% - 12px) * var(--split-r1) + 6px)', width: 'calc((100% - 12px) * (var(--split-r2) - var(--split-r1)))' } },
        { paneIndex: 2, style: { top: 0, bottom: 0, insetInlineStart: 'calc((100% - 12px) * var(--split-r2) + 12px)', insetInlineEnd: 0 } },
      ],
      gutters: [
        {
          id: 'gutter-cols-3-a',
          orientation: 'vertical',
          ratioKey: 'ratio',
          cssVarName: '--split-r1',
          valueNow: r1,
          minVal: 0.15,
          maxVal: Math.max(0.2, r2 - 0.15),
          style: { top: 0, bottom: 0, insetInlineStart: 'calc((100% - 12px) * var(--split-r1))', width: '6px' },
        },
        {
          id: 'gutter-cols-3-b',
          orientation: 'vertical',
          ratioKey: 'secondaryRatio',
          cssVarName: '--split-r2',
          valueNow: r2,
          minVal: Math.min(0.8, r1 + 0.15),
          maxVal: 0.85,
          style: { top: 0, bottom: 0, insetInlineStart: 'calc((100% - 12px) * var(--split-r2) + 6px)', width: '6px' },
        },
      ],
    };
  }

  if (layout === 'rows-3') {
    return {
      r1,
      r2,
      rc,
      boxes: [
        { paneIndex: 0, style: { top: 0, insetInlineStart: 0, insetInlineEnd: 0, height: 'calc((100% - 12px) * var(--split-r1))' } },
        { paneIndex: 1, style: { insetInlineStart: 0, insetInlineEnd: 0, top: 'calc((100% - 12px) * var(--split-r1) + 6px)', height: 'calc((100% - 12px) * (var(--split-r2) - var(--split-r1)))' } },
        { paneIndex: 2, style: { insetInlineStart: 0, insetInlineEnd: 0, top: 'calc((100% - 12px) * var(--split-r2) + 12px)', bottom: 0 } },
      ],
      gutters: [
        {
          id: 'gutter-rows-3-a',
          orientation: 'horizontal',
          ratioKey: 'ratio',
          cssVarName: '--split-r1',
          valueNow: r1,
          minVal: 0.15,
          maxVal: Math.max(0.2, r2 - 0.15),
          style: { insetInlineStart: 0, insetInlineEnd: 0, top: 'calc((100% - 12px) * var(--split-r1))', height: '6px' },
        },
        {
          id: 'gutter-rows-3-b',
          orientation: 'horizontal',
          ratioKey: 'secondaryRatio',
          cssVarName: '--split-r2',
          valueNow: r2,
          minVal: Math.min(0.8, r1 + 0.15),
          maxVal: 0.85,
          style: { insetInlineStart: 0, insetInlineEnd: 0, top: 'calc((100% - 12px) * var(--split-r2) + 6px)', height: '6px' },
        },
      ],
    };
  }

  if (layout === 'main-left-3') {
    return {
      r1,
      r2,
      rc,
      boxes: [
        { paneIndex: 0, style: { top: 0, bottom: 0, insetInlineStart: 0, width: 'calc((100% - 6px) * var(--split-r1))' } },
        { paneIndex: 1, style: { top: 0, insetInlineStart: 'calc((100% - 6px) * var(--split-r1) + 6px)', insetInlineEnd: 0, height: 'calc((100% - 6px) * var(--split-rc))' } },
        { paneIndex: 2, style: { top: 'calc((100% - 6px) * var(--split-rc) + 6px)', bottom: 0, insetInlineStart: 'calc((100% - 6px) * var(--split-r1) + 6px)', insetInlineEnd: 0 } },
      ],
      gutters: [
        {
          id: 'gutter-main-left-v',
          orientation: 'vertical',
          ratioKey: 'ratio',
          cssVarName: '--split-r1',
          valueNow: r1,
          minVal: 0.2,
          maxVal: 0.8,
          style: { top: 0, bottom: 0, insetInlineStart: 'calc((100% - 6px) * var(--split-r1))', width: '6px' },
        },
        {
          id: 'gutter-main-left-h',
          orientation: 'horizontal',
          ratioKey: 'crossRatio',
          cssVarName: '--split-rc',
          valueNow: rc,
          minVal: 0.2,
          maxVal: 0.8,
          style: { top: 'calc((100% - 6px) * var(--split-rc))', insetInlineStart: 'calc((100% - 6px) * var(--split-r1) + 6px)', insetInlineEnd: 0, height: '6px' },
        },
      ],
    };
  }

  if (layout === 'main-top-3') {
    return {
      r1,
      r2,
      rc,
      boxes: [
        { paneIndex: 0, style: { top: 0, insetInlineStart: 0, insetInlineEnd: 0, height: 'calc((100% - 6px) * var(--split-r1))' } },
        { paneIndex: 1, style: { top: 'calc((100% - 6px) * var(--split-r1) + 6px)', bottom: 0, insetInlineStart: 0, width: 'calc((100% - 6px) * var(--split-rc))' } },
        { paneIndex: 2, style: { top: 'calc((100% - 6px) * var(--split-r1) + 6px)', bottom: 0, insetInlineStart: 'calc((100% - 6px) * var(--split-rc) + 6px)', insetInlineEnd: 0 } },
      ],
      gutters: [
        {
          id: 'gutter-main-top-h',
          orientation: 'horizontal',
          ratioKey: 'ratio',
          cssVarName: '--split-r1',
          valueNow: r1,
          minVal: 0.2,
          maxVal: 0.8,
          style: { top: 'calc((100% - 6px) * var(--split-r1))', insetInlineStart: 0, insetInlineEnd: 0, height: '6px' },
        },
        {
          id: 'gutter-main-top-v',
          orientation: 'vertical',
          ratioKey: 'crossRatio',
          cssVarName: '--split-rc',
          valueNow: rc,
          minVal: 0.2,
          maxVal: 0.8,
          style: { top: 'calc((100% - 6px) * var(--split-r1) + 6px)', bottom: 0, insetInlineStart: 'calc((100% - 6px) * var(--split-rc))', width: '6px' },
        },
      ],
    };
  }

  return {
    r1,
    r2,
    rc,
    boxes: [
      { paneIndex: 0, style: { top: 0, insetInlineStart: 0, width: 'calc((100% - 6px) * var(--split-r1))', height: 'calc((100% - 6px) * var(--split-rc))' } },
      { paneIndex: 1, style: { top: 0, insetInlineStart: 'calc((100% - 6px) * var(--split-r1) + 6px)', insetInlineEnd: 0, height: 'calc((100% - 6px) * var(--split-rc))' } },
      { paneIndex: 2, style: { top: 'calc((100% - 6px) * var(--split-rc) + 6px)', bottom: 0, insetInlineStart: 0, width: 'calc((100% - 6px) * var(--split-r1))' } },
      { paneIndex: 3, style: { top: 'calc((100% - 6px) * var(--split-rc) + 6px)', bottom: 0, insetInlineStart: 'calc((100% - 6px) * var(--split-r1) + 6px)', insetInlineEnd: 0 } },
    ],
    gutters: [
      {
        id: 'gutter-grid-4-v',
        orientation: 'vertical',
        ratioKey: 'ratio',
        cssVarName: '--split-r1',
        valueNow: r1,
        minVal: 0.2,
        maxVal: 0.8,
        style: { top: 0, bottom: 0, insetInlineStart: 'calc((100% - 6px) * var(--split-r1))', width: '6px' },
      },
      {
        id: 'gutter-grid-4-h',
        orientation: 'horizontal',
        ratioKey: 'crossRatio',
        cssVarName: '--split-rc',
        valueNow: rc,
        minVal: 0.2,
        maxVal: 0.8,
        style: { top: 'calc((100% - 6px) * var(--split-rc))', insetInlineStart: 0, insetInlineEnd: 0, height: '6px' },
      },
    ],
  };
}

export interface GutterDragConfig {
  orientation: 'vertical' | 'horizontal';
  cssVarName: SplitCssVarName;
  initialVal: number;
  minVal: number;
  maxVal: number;
  sendRatio: (nextVal: number) => Promise<unknown>;
  scope: string;
}

/**
 * Serialized pointer-drag controller for both `cols-2` and multi-pane split gutters.
 * Updates CSS custom properties directly during 60fps drag and queues ratio IPCs
 * strictly in order so late in-flight frames never snap back over a commit or rollback.
 */
export function useGutterDrag(viewportRef: React.RefObject<HTMLDivElement | null>) {
  const dragCleanupRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    return () => {
      dragCleanupRef.current?.();
      dragCleanupRef.current = null;
    };
  }, []);

  return useCallback(
    (e: React.PointerEvent<HTMLDivElement>, cfg: GutterDragConfig) => {
      if (e.button !== 0) return;
      const vp = viewportRef.current;
      if (!vp) return;
      const rect = vp.getBoundingClientRect();
      const isVerticalGutter = cfg.orientation === 'vertical';
      if (isVerticalGutter ? rect.width <= 0 : rect.height <= 0) return;

      e.preventDefault();
      dragCleanupRef.current?.();
      const dividerEl = e.currentTarget;
      const pointerId = e.pointerId;
      try {
        dividerEl.setPointerCapture(pointerId);
      } catch (err) {
        logIgnoredError('SplitViewStage.setPointerCapture', err);
      }

      let raf = 0;
      let dragging = true;
      const { initialVal, minVal, maxVal, cssVarName, sendRatio, scope } = cfg;
      let pendingVal = initialVal;
      let lastDispatchedVal = initialVal;
      let queuedPhase: 'live' | 'commit' | 'rollback' | null = null;
      let queuedVal: number | null = null;
      let ipcInFlight = false;
      let moved = false;

      const enqueueRatio = (val: number, phase: 'live' | 'commit' | 'rollback') => {
        if (phase === 'live' && val === lastDispatchedVal && queuedVal === null) return;
        if (ipcInFlight) {
          queuedVal = val;
          queuedPhase = phase;
          return;
        }
        lastDispatchedVal = val;
        ipcInFlight = true;
        void sendRatio(val)
          .catch((err) => logIgnoredError(`${scope}.${phase}`, err))
          .finally(() => {
            ipcInFlight = false;
            if (queuedVal !== null && queuedPhase !== null) {
              const nextVal = queuedVal;
              const nextPhase = queuedPhase;
              queuedVal = null;
              queuedPhase = null;
              if (nextPhase !== 'live' || nextVal !== lastDispatchedVal) {
                enqueueRatio(nextVal, nextPhase);
              }
            } else if (dragging && pendingVal !== lastDispatchedVal) {
              enqueueRatio(pendingVal, 'live');
            }
          });
      };

      const applyRatioFrame = () => {
        raf = 0;
        vp.style.setProperty(cssVarName, String(pendingVal));
        dividerEl.setAttribute('aria-valuenow', String(Math.round(pendingVal * 100)));
        if (dragging && pendingVal !== lastDispatchedVal) {
          enqueueRatio(pendingVal, 'live');
        }
      };

      const onMove = (ev: PointerEvent) => {
        if (ev.pointerId !== pointerId) return;
        const raw = isVerticalGutter
          ? isDocumentRtl()
            ? (rect.right - ev.clientX) / rect.width
            : (ev.clientX - rect.left) / rect.width
          : (ev.clientY - rect.top) / rect.height;
        const nextVal = Number(Math.max(minVal, Math.min(maxVal, raw)).toFixed(3));
        if (nextVal !== pendingVal) {
          moved = true;
          pendingVal = nextVal;
        }
        if (!raf) {
          raf = window.requestAnimationFrame(applyRatioFrame);
        }
      };

      const cleanup = () => {
        dragging = false;
        if (raf) {
          window.cancelAnimationFrame(raf);
          raf = 0;
        }
        window.removeEventListener('pointermove', onMove, true);
        window.removeEventListener('pointerup', onUp, true);
        window.removeEventListener('pointercancel', onCancel, true);
        window.removeEventListener('blur', onCancel);
        try {
          if (dividerEl.hasPointerCapture?.(pointerId)) {
            dividerEl.releasePointerCapture(pointerId);
          }
        } catch (err) {
          logIgnoredError('SplitViewStage.releasePointerCapture', err);
        }
        if (dragCleanupRef.current === cleanup) {
          dragCleanupRef.current = null;
        }
      };

      const onUp = (ev: PointerEvent) => {
        if (ev.pointerId !== pointerId) return;
        const finalVal = pendingVal;
        const didMove = moved && (finalVal !== initialVal || lastDispatchedVal !== finalVal);
        cleanup();
        if (didMove) {
          vp.style.setProperty(cssVarName, String(finalVal));
          dividerEl.setAttribute('aria-valuenow', String(Math.round(finalVal * 100)));
          if (lastDispatchedVal !== finalVal || queuedVal !== finalVal) {
            enqueueRatio(finalVal, 'commit');
          }
        } else {
          vp.style.setProperty(cssVarName, String(initialVal));
          dividerEl.setAttribute('aria-valuenow', String(Math.round(initialVal * 100)));
        }
      };

      const onCancel = (ev?: Event) => {
        if (ev && 'pointerId' in ev && (ev as PointerEvent).pointerId !== pointerId) {
          return;
        }
        const needsRollback =
          lastDispatchedVal !== initialVal || (queuedVal !== null && queuedVal !== initialVal);
        cleanup();
        vp.style.setProperty(cssVarName, String(initialVal));
        dividerEl.setAttribute('aria-valuenow', String(Math.round(initialVal * 100)));
        if (needsRollback) {
          enqueueRatio(initialVal, 'rollback');
        }
      };

      dragCleanupRef.current = cleanup;
      window.addEventListener('pointermove', onMove, true);
      window.addEventListener('pointerup', onUp, true);
      window.addEventListener('pointercancel', onCancel, true);
      window.addEventListener('blur', onCancel);
    },
    [viewportRef]
  );
}
