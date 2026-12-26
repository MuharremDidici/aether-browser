import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type React from 'react';

const DEFAULT_FALLBACK_VIEWPORT_HEIGHT = 800;
const HEIGHT_EPSILON_PX = 0.5;

export interface UseVirtualListOptions<T> {
  items: readonly T[];
  /** Fixed row height (px), or estimated height for unmeasured rows when `measureElement` is used. */
  itemHeight: number;
  overscan?: number;
  /** Virtual viewport height (px) used when `container.clientHeight === 0` (e.g. happy-dom tests). */
  fallbackViewportHeight?: number;
  /** Optional stable key extractor so dynamic measurements follow items across filters/reorders. */
  getItemKey?: (item: T, index: number) => string | number;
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
  /** Optional ref callback helper to measure variable-height rows dynamically via `ResizeObserver`. */
  measureElement?: (index: number, el: HTMLElement | null) => void;
  /** Optional callback ref alternative to `containerRef` for conditional mounts. */
  setContainerRef?: (el: E | null) => void;
  /** Clears cached dynamic row measurements. */
  resetMeasurements?: () => void;
}

function findStartIndex(offsets: Float64Array, scrollTop: number, count: number): number {
  let low = 0;
  let high = count - 1;
  while (low <= high) {
    const mid = (low + high) >>> 1;
    const midEnd = offsets[mid + 1] ?? 0;
    if (midEnd <= scrollTop) {
      low = mid + 1;
    } else {
      high = mid - 1;
    }
  }
  return Math.max(0, Math.min(count - 1, low));
}

function readElementHeight(el: HTMLElement): number {
  const rect = typeof el.getBoundingClientRect === 'function' ? el.getBoundingClientRect() : null;
  if (rect && Number.isFinite(rect.height) && rect.height > 0) {
    return rect.height;
  }
  return Number.isFinite(el.offsetHeight) && el.offsetHeight > 0 ? el.offsetHeight : 0;
}

/**
 * List virtualization hook supporting both fast O(1) fixed-height rows and optional
 * dynamic/variable-height measurement via `measureElement` + prefix-sum cache + `ResizeObserver`.
 * Falls back to an 800px virtual viewport when `container.clientHeight === 0`
 * so initial items still render deterministically in headless/happy-dom tests.
 */
export function useVirtualList<T, E extends HTMLElement = HTMLDivElement>({
  items,
  itemHeight,
  overscan = 4,
  fallbackViewportHeight = DEFAULT_FALLBACK_VIEWPORT_HEIGHT,
  getItemKey,
}: UseVirtualListOptions<T>): UseVirtualListResult<T, E> {
  const backingContainerRef = useRef<E | null>(null);
  const mountedRef = useRef(true);
  const [containerEl, setContainerEl] = useState<E | null>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [measuredHeight, setMeasuredHeight] = useState(0);
  const [measuredHeights, setMeasuredHeights] = useState<ReadonlyMap<string | number, number>>(
    () => new Map()
  );

  const itemsRef = useRef(items);
  const getItemKeyRef = useRef(getItemKey);
  const pendingHeightsRef = useRef<Map<string | number, number>>(new Map());
  const keyToNodeRef = useRef<Map<string | number, HTMLElement>>(new Map());
  const nodeToKeyRef = useRef<Map<HTMLElement, string | number>>(new Map());
  const itemRoRef = useRef<ResizeObserver | null>(null);
  const bumpRafRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const setContainerRef = useCallback((node: E | null) => {
    if (backingContainerRef.current === node) return;
    backingContainerRef.current = node;
    if (mountedRef.current) {
      setContainerEl(node);
    }
  }, []);

  const containerRef = useMemo<React.RefObject<E | null>>(() => {
    const refObj: React.RefObject<E | null> = { current: null };
    Object.defineProperty(refObj, 'current', {
      enumerable: true,
      get() {
        return backingContainerRef.current;
      },
      set(node: E | null) {
        setContainerRef(node);
      },
    });
    return refObj;
  }, [setContainerRef]);

  useEffect(() => {
    itemsRef.current = items;
    getItemKeyRef.current = getItemKey;
  }, [items, getItemKey]);

  const safeItemHeight = Number.isFinite(itemHeight) && itemHeight > 0 ? itemHeight : 1;
  const safeOverscan = Number.isFinite(overscan) && overscan >= 0 ? Math.floor(overscan) : 0;
  const safeFallbackHeight =
    Number.isFinite(fallbackViewportHeight) && fallbackViewportHeight > 0
      ? fallbackViewportHeight
      : DEFAULT_FALLBACK_VIEWPORT_HEIGHT;

  const flushPendingHeights = useCallback(() => {
    const pending = pendingHeightsRef.current;
    if (pending.size === 0 || !mountedRef.current) return;
    const batch = Array.from(pending.entries());
    pending.clear();
    setMeasuredHeights((prev) => {
      let next: Map<string | number, number> | null = null;
      for (const [key, nextHeight] of batch) {
        const prevHeight = prev.get(key);
        if (prevHeight === undefined || Math.abs(prevHeight - nextHeight) >= HEIGHT_EPSILON_PX) {
          if (!next) next = new Map(prev);
          next.set(key, nextHeight);
        }
      }
      return next ?? prev;
    });
  }, []);

  const scheduleMeasureBump = useCallback(() => {
    if (bumpRafRef.current) return;
    if (typeof window !== 'undefined' && typeof window.requestAnimationFrame === 'function') {
      bumpRafRef.current = window.requestAnimationFrame(() => {
        bumpRafRef.current = 0;
        flushPendingHeights();
      });
    } else {
      flushPendingHeights();
    }
  }, [flushPendingHeights]);

  const recordNodeHeight = useCallback(
    (key: string | number, nextHeight: number, immediate = false) => {
      if (!Number.isFinite(nextHeight) || nextHeight <= 0) return;
      const queuedHeight = pendingHeightsRef.current.get(key);
      if (queuedHeight !== undefined && Math.abs(queuedHeight - nextHeight) < HEIGHT_EPSILON_PX) {
        return;
      }
      pendingHeightsRef.current.set(key, nextHeight);
      if (immediate) {
        flushPendingHeights();
      } else {
        scheduleMeasureBump();
      }
    },
    [flushPendingHeights, scheduleMeasureBump]
  );

  // Dynamically observe the active container element across conditional mounts/remounts.
  useEffect(() => {
    if (!containerEl) {
      setMeasuredHeight((prev) => (prev === 0 ? prev : 0));
      return;
    }

    const syncHeight = () => {
      const h = containerEl.clientHeight;
      setMeasuredHeight((prev) => (prev === h ? prev : h));
    };

    syncHeight();
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(syncHeight) : null;
    ro?.observe(containerEl);

    return () => {
      ro?.disconnect();
    };
  }, [containerEl]);

  // Prune stale measurements and observers when items are removed or keys change.
  useEffect(() => {
    const activeKeys = new Set<string | number>();
    for (let i = 0; i < items.length; i += 1) {
      const item = items[i];
      const key = item !== undefined && getItemKey ? getItemKey(item, i) : i;
      activeKeys.add(key);
    }

    for (const [key, node] of Array.from(keyToNodeRef.current.entries())) {
      if (!activeKeys.has(key)) {
        itemRoRef.current?.unobserve(node);
        nodeToKeyRef.current.delete(node);
        keyToNodeRef.current.delete(key);
      }
    }

    for (const key of Array.from(pendingHeightsRef.current.keys())) {
      if (!activeKeys.has(key)) {
        pendingHeightsRef.current.delete(key);
      }
    }

    setMeasuredHeights((prev) => {
      if (prev.size === 0) return prev;
      let next: Map<string | number, number> | null = null;
      for (const key of prev.keys()) {
        if (!activeKeys.has(key)) {
          if (!next) next = new Map(prev);
          next.delete(key);
        }
      }
      return next ?? prev;
    });
  }, [items, getItemKey]);

  useEffect(() => {
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver((entries) => {
      let changed = false;
      for (const entry of entries) {
        const target = entry.target as HTMLElement;
        const key = nodeToKeyRef.current.get(target);
        if (key === undefined) continue;
        const nextH =
          entry.borderBoxSize?.[0]?.blockSize ??
          entry.contentRect?.height ??
          readElementHeight(target);
        if (!Number.isFinite(nextH) || nextH <= 0) continue;
        const queuedH = pendingHeightsRef.current.get(key);
        if (queuedH === undefined || Math.abs(queuedH - nextH) >= HEIGHT_EPSILON_PX) {
          pendingHeightsRef.current.set(key, nextH);
          changed = true;
        }
      }
      if (changed) {
        scheduleMeasureBump();
      }
    });
    itemRoRef.current = ro;
    for (const node of keyToNodeRef.current.values()) {
      ro.observe(node);
    }
    return () => {
      if (bumpRafRef.current && typeof window !== 'undefined') {
        window.cancelAnimationFrame(bumpRafRef.current);
        bumpRafRef.current = 0;
      }
      ro.disconnect();
      itemRoRef.current = null;
    };
  }, [scheduleMeasureBump]);

  const measureElement = useCallback(
    (index: number, el: HTMLElement | null) => {
      const item = itemsRef.current[index];
      const key =
        item !== undefined && getItemKeyRef.current ? getItemKeyRef.current(item, index) : index;
      const prevNode = keyToNodeRef.current.get(key);

      if (!el) {
        if (prevNode) {
          itemRoRef.current?.unobserve(prevNode);
          nodeToKeyRef.current.delete(prevNode);
          keyToNodeRef.current.delete(key);
        }
        return;
      }

      if (prevNode && prevNode !== el) {
        itemRoRef.current?.unobserve(prevNode);
        nodeToKeyRef.current.delete(prevNode);
      }

      keyToNodeRef.current.set(key, el);
      nodeToKeyRef.current.set(el, key);
      itemRoRef.current?.observe(el);

      const h = readElementHeight(el);
      if (h > 0) {
        recordNodeHeight(key, h, false);
      }
    },
    [recordNodeHeight]
  );

  const resetMeasurements = useCallback(() => {
    pendingHeightsRef.current.clear();
    setMeasuredHeights((prev) => (prev.size === 0 ? prev : new Map()));
  }, []);

  const onScroll = useCallback((e: React.UIEvent<E>) => {
    const nextTop = e.currentTarget.scrollTop;
    setScrollTop((prev) => (prev === nextTop ? prev : nextTop));
  }, []);

  const hasDynamicMeasurements = measuredHeights.size > 0;
  const viewportHeight = measuredHeight > 0 ? measuredHeight : safeFallbackHeight;

  const prefixOffsets = useMemo(() => {
    if (!hasDynamicMeasurements || items.length === 0) return null;
    const offsets = new Float64Array(items.length + 1);
    for (let i = 0; i < items.length; i += 1) {
      const item = items[i];
      const key = item !== undefined && getItemKey ? getItemKey(item, i) : i;
      const h = measuredHeights.get(key);
      offsets[i + 1] =
        (offsets[i] ?? 0) + (h !== undefined && h > 0 ? h : safeItemHeight);
    }
    return offsets;
  }, [hasDynamicMeasurements, items, getItemKey, safeItemHeight, measuredHeights]);

  const totalHeight = prefixOffsets
    ? (prefixOffsets[items.length] ?? 0)
    : items.length * safeItemHeight;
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

    if (!prefixOffsets) {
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
    }

    const rawStart = findStartIndex(prefixOffsets, clampedScrollTop, items.length);
    const viewBottom = clampedScrollTop + viewportHeight;
    let rawEnd = rawStart + 1;
    while (rawEnd < items.length && (prefixOffsets[rawEnd] ?? 0) < viewBottom) {
      rawEnd += 1;
    }
    const start = Math.max(0, rawStart - safeOverscan);
    const end = Math.min(items.length, rawEnd + safeOverscan);

    const entries: VirtualListEntry<T>[] = [];
    for (let i = start; i < end; i += 1) {
      const item = items[i];
      if (item !== undefined) {
        entries.push({
          item,
          index: i,
          offsetTop: prefixOffsets[i] ?? 0,
        });
      }
    }

    return {
      startIndex: start,
      endIndex: end,
      offsetY: prefixOffsets[start] ?? 0,
      visibleItems: entries,
    };
  }, [items, prefixOffsets, clampedScrollTop, safeItemHeight, viewportHeight, safeOverscan]);

  return {
    containerRef,
    totalHeight,
    startIndex,
    endIndex,
    offsetY,
    visibleItems,
    onScroll,
    measureElement,
    setContainerRef,
    resetMeasurements,
  };
}
