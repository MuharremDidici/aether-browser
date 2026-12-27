import React, { useEffect, useRef } from 'react';
import type { OverlayCutoutRect } from '@shared/types';
import type { OverlayCutoutViewportMeta } from '@shared/types/tabs';
import {
  useApi,
  useCutoutVersion,
  useOmniboxOverlay,
} from '../store/useBrowserStore';
import { logIgnoredError } from '../utils/logIgnoredError';
import { useLatestRef } from '../hooks/useLatestRef';

function roundCutoutCoord(value: number): number {
  const snapped = Number(value.toFixed(2));
  return Object.is(snapped, -0) ? 0 : snapped;
}

function readEffectiveDpr(): number {
  if (typeof window === 'undefined') return 1;
  const raw = window.devicePixelRatio;
  return Number.isFinite(raw) && raw > 0 ? raw : 1;
}

function readViewportMeta(): OverlayCutoutViewportMeta {
  if (typeof window === 'undefined') {
    return { devicePixelRatio: 1, viewportWidth: 0, viewportHeight: 0 };
  }
  return {
    devicePixelRatio: readEffectiveDpr(),
    viewportWidth: Number.isFinite(window.innerWidth) ? window.innerWidth : 0,
    viewportHeight: Number.isFinite(window.innerHeight) ? window.innerHeight : 0,
  };
}

function shouldPreserveChromeFocus(hasStaticFloatingUi: boolean): boolean {
  if (hasStaticFloatingUi) return true;
  if (typeof document === 'undefined') return false;
  const el = document.activeElement as HTMLElement | null;
  if (!el) return false;
  if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') return true;
  if (el.isContentEditable) return true;
  const ce = el.getAttribute?.('contenteditable');
  if (ce !== null && ce !== 'false') return true;
  return Boolean(
    el.closest?.('.aether-omnibox, [data-aether-cutout="true"], [role="dialog"]')
  );
}

export interface OverlayCutoutSyncProps {
  hasVisibleWebTab: boolean;
  hasBlockingOverlay: boolean;
  hasStaticFloatingUi: boolean;
  fullscreenChromeRevealed: boolean;
  showBookmarksBar: boolean;
  sidebarPanel: string;
  verticalTabsCollapsed: boolean;
  tabLayout: string;
  chromeStyle: string;
  zenMode: boolean;
  splitViewEnabled: boolean;
  splitViewRatio: number;
  glanceOpen?: boolean;
  sidebarAutoHide?: boolean;
  sidebarAutoHideRevealed?: boolean;
  isFullScreen: boolean;
  viewportRef: React.RefObject<HTMLDivElement | null>;
  viewportEl: HTMLDivElement | null;
  overlayRegionRef: React.RefObject<HTMLDivElement | null>;
  bookmarksRegionRef: React.RefObject<HTMLDivElement | null>;
  toolbarRegionRef: React.RefObject<HTMLDivElement | null>;
  verticalRegionRef: React.RefObject<HTMLDivElement | null>;
  radiusCacheRef: React.MutableRefObject<WeakMap<HTMLElement, number>>;
}

/** Isolated cutout observer so Omnibox dropdown & split-drag updates never tear down DOM observers. */
export const OverlayCutoutSync: React.FC<OverlayCutoutSyncProps> = React.memo(
  ({
    hasVisibleWebTab,
    hasBlockingOverlay,
    hasStaticFloatingUi,
    fullscreenChromeRevealed,
    showBookmarksBar,
    sidebarPanel,
    verticalTabsCollapsed,
    tabLayout,
    chromeStyle,
    zenMode,
    splitViewEnabled,
    splitViewRatio,
    glanceOpen = false,
    sidebarAutoHide = false,
    sidebarAutoHideRevealed = false,
    isFullScreen: isFullScreenProp,
    viewportRef,
    viewportEl,
    overlayRegionRef,
    bookmarksRegionRef,
    toolbarRegionRef,
    verticalRegionRef,
    radiusCacheRef,
  }) => {
    const api = useApi();
    const { omniboxDropdownOpen } = useOmniboxOverlay();
    const { cutoutCacheVersion } = useCutoutVersion();
    const lastCutoutSigRef = useRef<string>('');
    const hadCutoutsRef = useRef(false);
    const hasActiveFloatingUi = hasStaticFloatingUi || omniboxDropdownOpen || fullscreenChromeRevealed;

    const stateRef = useLatestRef({
      isFullScreen: isFullScreenProp,
      hasVisibleWebTab,
      hasBlockingOverlay,
      hasStaticFloatingUi,
      showBookmarksBar,
      viewportEl,
    });

    const scheduleSyncRef = useRef<() => void>(() => {});
    const ensureObserversRef = useRef<() => void>(() => {});

    // Attach observers & listeners ONCE; volatile state is read via stateRef.
    useEffect(() => {
      let rafId = 0;
      const observedCutouts = new Set<HTMLElement>();
      const observedCutoutAttrs = new Set<HTMLElement>();
      const observedMoRoots = new WeakSet<HTMLElement>();
      const observedViewports = new WeakSet<HTMLElement>();

      const scheduleSync = () => {
        if (!rafId) {
          rafId = window.requestAnimationFrame(syncCutouts);
        }
      };

      const syncCutoutsNow = () => {
        if (rafId) {
          window.cancelAnimationFrame(rafId);
          rafId = 0;
        }
        syncCutouts();
      };

      const ro =
        typeof ResizeObserver !== 'undefined' ? new ResizeObserver(() => scheduleSync()) : null;
      const mo = new MutationObserver(scheduleSync);
      const cutoutAttrMo = new MutationObserver(scheduleSync);

      const overlayRootObserveOptions: MutationObserverInit = {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: [
          'data-aether-cutout',
          'data-cutout-interactive',
          'data-aether-cutout-persistent',
          'data-aether-cutout-suppress',
        ],
      };

      const cutoutGeometryObserveOptions: MutationObserverInit = {
        attributes: true,
        attributeFilter: ['style', 'class'],
      };

      const ensureObservers = () => {
        const s = stateRef.current;
        const targetViewport = s.viewportEl ?? viewportRef.current;
        if (ro && targetViewport && !observedViewports.has(targetViewport)) {
          observedViewports.add(targetViewport);
          ro.observe(targetViewport);
        }
        if (overlayRegionRef.current && !observedMoRoots.has(overlayRegionRef.current)) {
          observedMoRoots.add(overlayRegionRef.current);
          mo.observe(overlayRegionRef.current, overlayRootObserveOptions);
        }
        if (
          s.showBookmarksBar &&
          bookmarksRegionRef.current &&
          !observedMoRoots.has(bookmarksRegionRef.current)
        ) {
          observedMoRoots.add(bookmarksRegionRef.current);
          mo.observe(bookmarksRegionRef.current, { childList: true, subtree: true });
        }
        if (toolbarRegionRef.current && !observedMoRoots.has(toolbarRegionRef.current)) {
          observedMoRoots.add(toolbarRegionRef.current);
          mo.observe(toolbarRegionRef.current, { childList: true, subtree: true });
        }
        if (verticalRegionRef.current && !observedMoRoots.has(verticalRegionRef.current)) {
          observedMoRoots.add(verticalRegionRef.current);
          mo.observe(verticalRegionRef.current, overlayRootObserveOptions);
        }
      };

      const collectCutoutNodes = (showBmBar: boolean, isFullScreen: boolean): HTMLElement[] => {
        const nodes: HTMLElement[] = [];
        const regions: Array<HTMLElement | null> = isFullScreen
          ? [overlayRegionRef.current]
          : [
              overlayRegionRef.current,
              showBmBar ? bookmarksRegionRef.current : null,
              toolbarRegionRef.current,
              verticalRegionRef.current,
            ];
        for (const region of regions) {
          if (!region) continue;
          region.querySelectorAll<HTMLElement>('[data-aether-cutout="true"]').forEach((el) => {
            if (el.closest('[data-aether-cutout-suppress="true"]')) return;
            nodes.push(el);
          });
        }
        return nodes;
      };

      const clearObservedCutouts = () => {
        if (ro && observedCutouts.size > 0) {
          for (const prevEl of observedCutouts) {
            ro.unobserve(prevEl);
          }
          observedCutouts.clear();
        }
        if (observedCutoutAttrs.size > 0) {
          cutoutAttrMo.disconnect();
          observedCutoutAttrs.clear();
        }
      };

      const emitEmptyCutouts = (prefix: string) => {
        clearObservedCutouts();
        const hadCutouts = hadCutoutsRef.current;
        hadCutoutsRef.current = false;
        const preserveChromeFocus = shouldPreserveChromeFocus(stateRef.current.hasStaticFloatingUi);
        const viewportMeta = readViewportMeta();
        const metaSig = `${viewportMeta.devicePixelRatio},${viewportMeta.viewportWidth},${viewportMeta.viewportHeight}`;
        const emptySig = `${prefix}#${preserveChromeFocus ? 1 : 0}@${metaSig}`;
        if (!hadCutouts && lastCutoutSigRef.current === emptySig) {
          return;
        }
        lastCutoutSigRef.current = emptySig;
        api.window
          .setOverlayCutouts([], false, preserveChromeFocus, viewportMeta)
          .catch((err) => logIgnoredError('OverlayCutoutSync.clearCutouts', err));
      };

      function syncCutouts() {
        rafId = 0;
        const current = stateRef.current;

        if (!current.hasVisibleWebTab || current.hasBlockingOverlay) {
          emitEmptyCutouts('empty');
          return;
        }
        if (document.hidden || window.innerWidth === 0 || window.innerHeight === 0) return;

        ensureObservers();
        const nodes = collectCutoutNodes(current.showBookmarksBar, current.isFullScreen);
        // Zero-cutout MPO fast-path: skip ResizeObserver tracking, layout reads, and style recalcs.
        if (nodes.length === 0) {
          emitEmptyCutouts(current.isFullScreen ? 'empty-fs' : 'empty');
          return;
        }

        const activeSet = new Set<HTMLElement>(nodes);

        if (ro) {
          for (const prevEl of observedCutouts) {
            if (!activeSet.has(prevEl)) {
              ro.unobserve(prevEl);
              observedCutouts.delete(prevEl);
            }
          }
          for (const el of nodes) {
            if (!observedCutouts.has(el)) {
              ro.observe(el);
              observedCutouts.add(el);
            }
          }
        }

        let needAttrRebuild = false;
        for (const prevEl of observedCutoutAttrs) {
          if (!activeSet.has(prevEl)) {
            needAttrRebuild = true;
            break;
          }
        }
        if (needAttrRebuild) {
          cutoutAttrMo.disconnect();
          observedCutoutAttrs.clear();
        }
        for (const el of nodes) {
          if (!observedCutoutAttrs.has(el)) {
            cutoutAttrMo.observe(el, cutoutGeometryObserveOptions);
            observedCutoutAttrs.add(el);
          }
        }

        const rects: OverlayCutoutRect[] = [];
        let interactive = false;
        const vpRect = (current.viewportEl ?? viewportRef.current)?.getBoundingClientRect() ?? null;

        for (const el of nodes) {
          const r = el.getBoundingClientRect();
          if (r.width <= 0 || r.height <= 0) continue;
          if (
            vpRect &&
            vpRect.width > 0 &&
            vpRect.height > 0 &&
            r.left <= vpRect.left + 4 &&
            r.top <= vpRect.top + 4 &&
            r.right >= vpRect.right - 4 &&
            r.bottom >= vpRect.bottom - 4
          ) {
            continue;
          }
          let radius = radiusCacheRef.current.get(el);
          if (radius === undefined) {
            radius = roundCutoutCoord(
              parseFloat(window.getComputedStyle(el).borderTopLeftRadius || '0') || 0
            );
            radiusCacheRef.current.set(el, radius);
          }
          const persistent = el.dataset.aetherCutoutPersistent === 'true';
          rects.push({
            x: roundCutoutCoord(r.left),
            y: roundCutoutCoord(r.top),
            width: roundCutoutCoord(r.width),
            height: roundCutoutCoord(r.height),
            radius,
            ...(persistent ? { persistent: true, kind: 'persistent' } : {}),
          });
          if (el.dataset.cutoutInteractive === 'true') {
            interactive = true;
          }
        }

        hadCutoutsRef.current = rects.length > 0;
        const preserveChromeFocus = shouldPreserveChromeFocus(current.hasStaticFloatingUi);
        const viewportMeta = readViewportMeta();
        const metaSig = `${viewportMeta.devicePixelRatio},${viewportMeta.viewportWidth},${viewportMeta.viewportHeight}`;
        const emptyPrefix = current.isFullScreen ? 'empty-fs' : 'empty';
        const sig =
          rects.length === 0
            ? `${emptyPrefix}#${preserveChromeFocus ? 1 : 0}@${metaSig}`
            : `${rects
                .map(
                  (c) =>
                    `${c.x},${c.y},${c.width},${c.height},${c.radius},${c.persistent ? 1 : 0}`
                )
                .join('|')}#${interactive ? 1 : 0}#${preserveChromeFocus ? 1 : 0}@${metaSig}`;

        if (sig !== lastCutoutSigRef.current) {
          lastCutoutSigRef.current = sig;
          api.window
            .setOverlayCutouts(rects, interactive, preserveChromeFocus, viewportMeta)
            .catch((err) => logIgnoredError('OverlayCutoutSync.setCutouts', err));
        }
      }

      let disposed = false;
      let watchedDpr = readEffectiveDpr();
      let removeDprMediaListener: (() => void) | null = null;

      const handleDprShift = () => {
        radiusCacheRef.current = new WeakMap<HTMLElement, number>();
        lastCutoutSigRef.current = '';
        scheduleSync();
      };

      const watchDprChange = () => {
        removeDprMediaListener?.();
        removeDprMediaListener = null;
        if (disposed || typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
          return;
        }
        watchedDpr = readEffectiveDpr();
        const mql = window.matchMedia(`(resolution: ${watchedDpr}dppx)`);
        if (!mql) return;
        const onDprChange = () => {
          if (disposed) return;
          watchDprChange();
          handleDprShift();
        };
        if (typeof mql.addEventListener === 'function') {
          mql.addEventListener('change', onDprChange);
          removeDprMediaListener = () => {
            mql.removeEventListener('change', onDprChange);
          };
        } else if (typeof mql.addListener === 'function') {
          mql.addListener(onDprChange);
          removeDprMediaListener = () => {
            mql.removeListener(onDprChange);
          };
        }
      };

      const onVisualViewportResize = () => {
        if (readEffectiveDpr() !== watchedDpr) {
          watchDprChange();
          handleDprShift();
          return;
        }
        scheduleSync();
      };

      scheduleSyncRef.current = scheduleSync;
      ensureObserversRef.current = ensureObservers;
      ensureObservers();
      scheduleSync();
      watchDprChange();

      const unsubDismiss = api.on.dismissOverlays(() => {
        lastCutoutSigRef.current = '';
        scheduleSync();
      });

      const visualViewport = window.visualViewport;
      visualViewport?.addEventListener('resize', onVisualViewportResize);
      window.addEventListener('resize', scheduleSync);
      window.addEventListener('aether:sync-cutouts', scheduleSync);
      window.addEventListener('aether:sync-cutouts-now', syncCutoutsNow);
      document.addEventListener('visibilitychange', scheduleSync);
      return () => {
        disposed = true;
        if (rafId) window.cancelAnimationFrame(rafId);
        scheduleSyncRef.current = () => {};
        ensureObserversRef.current = () => {};
        removeDprMediaListener?.();
        removeDprMediaListener = null;
        unsubDismiss();
        mo.disconnect();
        cutoutAttrMo.disconnect();
        ro?.disconnect();
        observedCutouts.clear();
        observedCutoutAttrs.clear();
        visualViewport?.removeEventListener('resize', onVisualViewportResize);
        window.removeEventListener('resize', scheduleSync);
        window.removeEventListener('aether:sync-cutouts', scheduleSync);
        window.removeEventListener('aether:sync-cutouts-now', syncCutoutsNow);
        document.removeEventListener('visibilitychange', scheduleSync);
      };
    }, [
      api,
      viewportRef,
      overlayRegionRef,
      bookmarksRegionRef,
      toolbarRegionRef,
      verticalRegionRef,
      radiusCacheRef,
    ]);

    // Invalidate last sig only on structural layout/cache shifts (never on 60fps splitRatio drag).
    useEffect(() => {
      lastCutoutSigRef.current = '';
    }, [
      showBookmarksBar,
      sidebarPanel,
      verticalTabsCollapsed,
      tabLayout,
      chromeStyle,
      zenMode,
      cutoutCacheVersion,
      splitViewEnabled,
      glanceOpen,
      sidebarAutoHide,
      sidebarAutoHideRevealed,
      isFullScreenProp,
    ]);

    // Lightweight trigger when layout or overlay flags change (zero observer teardown).
    useEffect(() => {
      ensureObserversRef.current();
      scheduleSyncRef.current();
    }, [
      hasVisibleWebTab,
      hasBlockingOverlay,
      hasActiveFloatingUi,
      omniboxDropdownOpen,
      fullscreenChromeRevealed,
      showBookmarksBar,
      sidebarPanel,
      verticalTabsCollapsed,
      tabLayout,
      chromeStyle,
      zenMode,
      cutoutCacheVersion,
      splitViewEnabled,
      splitViewRatio,
      glanceOpen,
      sidebarAutoHide,
      sidebarAutoHideRevealed,
      isFullScreenProp,
      viewportEl,
    ]);

    return null;
  }
);
OverlayCutoutSync.displayName = 'OverlayCutoutSync';
