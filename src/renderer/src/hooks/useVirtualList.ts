import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type React from 'react';

const DEFAULT_FALLBACK_VIEWPORT_HEIGHT = 800;

export interface UseVirtualListOptions<T> {
  items: readonly T[];
  itemHeight: number;
  overscan?: number;
  /** Virtual viewport height (px) used when `container.clientHeight === 0` (e.g. happy-dom tests). */
  fallbackViewportHeight?: number;
}

export interface VirtualListEntry<T> {
  item: T;
  index: number;
  offsetTop: number;
}

export interface UseVirtualListResult<T, E extends HTMLElement = HTMLDivElement> {
  containerRef: React.RefObject<E | null>;
  totalHeight: number;
  startIndex: number;
  endIndex: number;
  offsetY: number;
  visibleItems: VirtualListEntry<T>[];
  onScroll: (e: React.UIEvent<E>) => void;
}

/**
 * Lightweight fixed-height list virtualization hook.
 * Falls back to an 800px virtual viewport when `container.clientHeight === 0`
 * so initial items still render deterministically in headless/happy-dom tests.
 */
export function useVirtualList<T, E extends HTMLElement = HTMLDivElement>({
  items,
  itemHeight,
  overscan = 4,
  fallbackViewportHeight = DEFAULT_FALLBACK_VIEWPORT_HEIGHT,
}: UseVirtualListOptions<T>): UseVirtualListResult<T, E> {
  const containerRef = useRef<E | null>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [measuredHeight, setMeasuredHeight] = useState(0);

  const safeItemHeight = Number.isFinite(itemHeight) && itemHeight > 0 ? itemHeight : 1;
  const safeOverscan = Number.isFinite(overscan) && overscan >= 0 ? Math.floor(overscan) : 0;
  const safeFallbackHeight =
    Number.isFinite(fallbackViewportHeight) && fallbackViewportHeight > 0
      ? fallbackViewportHeight
      : DEFAULT_FALLBACK_VIEWPORT_HEIGHT;

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;

    const syncHeight = () => {
      const h = el.clientHeight;
      setMeasuredHeight((prev) => (prev === h ? prev : h));
    };
    const handleNativeScroll = () => {
      const nextTop = el.scrollTop;
      setScrollTop((prev) => (prev === nextTop ? prev : nextTop));
    };

    syncHeight();
    el.addEventListener('scroll', handleNativeScroll, { passive: true });
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(syncHeight) : null;
    ro?.observe(el);

    return () => {
      el.removeEventListener('scroll', handleNativeScroll);
      ro?.disconnect();
    };
  }, [items.length]);

  const onScroll = useCallback((e: React.UIEvent<E>) => {
    const nextTop = e.currentTarget.scrollTop;
    setScrollTop((prev) => (prev === nextTop ? prev : nextTop));
  }, []);

  const viewportHeight = measuredHeight > 0 ? measuredHeight : safeFallbackHeight;
  const totalHeight = items.length * safeItemHeight;
  const maxScrollTop = Math.max(0, totalHeight - viewportHeight);
  const clampedScrollTop = Math.min(Math.max(0, scrollTop), maxScrollTop);

  const { startIndex, endIndex, offsetY, visibleItems } = useMemo(() => {
    if (items.length === 0) {
      return {
        startIndex: 0,
        endIndex: 0,
        offsetY: 0,
        visibleItems: [] as VirtualListEntry<T>[],
      };
    }

    const rawStart = Math.floor(clampedScrollTop / safeItemHeight);
    const visibleCount = Math.ceil(viewportHeight / safeItemHeight);
    const start = Math.max(0, rawStart - safeOverscan);
    const end = Math.min(items.length, rawStart + visibleCount + safeOverscan);

    const entries: VirtualListEntry<T>[] = [];
    for (let i = start; i < end; i += 1) {
      const item = items[i];
      if (item !== undefined) {
        entries.push({
          item,
          index: i,
          offsetTop: i * safeItemHeight,
        });
      }
    }

    return {
      startIndex: start,
      endIndex: end,
      offsetY: start * safeItemHeight,
      visibleItems: entries,
    };
  }, [items, clampedScrollTop, safeItemHeight, viewportHeight, safeOverscan]);

  return {
    containerRef,
    totalHeight,
    startIndex,
    endIndex,
    offsetY,
    visibleItems,
    onScroll,
  };
}
