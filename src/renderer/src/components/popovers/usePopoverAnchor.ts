import { useLayoutEffect, useMemo, useState } from 'react';
import type { AnchorRectLike } from '../AnchoredPopover';

/**
 * Escapes an attribute value for safe use inside CSS `[attr="value"]` selectors.
 */
function escapeCssAttrValue(value: string): string {
  return value.replace(/\\/g, '\\\\').replace(/"/g, '\\"');
}

/**
 * Builds an escaped `button[aria-label="..."]` selector for popover triggers.
 */
export function ariaLabelButtonSelector(label: string): string {
  return `button[aria-label="${escapeCssAttrValue(label)}"]`;
}

/**
 * Builds a dedicated `[data-popover-trigger="..."]` selector for chrome popover triggers.
 */
export function popoverTriggerSelector(trigger: string): string {
  return `[data-popover-trigger="${escapeCssAttrValue(trigger)}"]`;
}

export type ControlCenterAnchorSource = 'vertical' | 'caption' | 'toolbar' | 'island' | 'zen' | null;

let lastControlCenterAnchorSource: ControlCenterAnchorSource = null;
let controlCenterAnchorVersion = 0;

export function setControlCenterAnchorSource(source: ControlCenterAnchorSource): void {
  lastControlCenterAnchorSource = source;
  controlCenterAnchorVersion += 1;
}

export function getControlCenterAnchorSource(): ControlCenterAnchorSource {
  return lastControlCenterAnchorSource;
}

export function getControlCenterAnchorSourceVersion(): number {
  return controlCenterAnchorVersion;
}

function sameRect(a: AnchorRectLike | null, b: AnchorRectLike | null): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  return (
    a.left === b.left &&
    a.top === b.top &&
    a.right === b.right &&
    a.bottom === b.bottom &&
    a.width === b.width &&
    a.height === b.height
  );
}

/**
 * Synchronously locates the first visible element matching `selectors` (skipping NTP dock
 * triggers so chrome popovers never anchor to New Tab bottom dock buttons on aria-label collisions).
 */
function resolveAnchorRect(
  selectors: readonly string[]
): { element: HTMLElement; rect: AnchorRectLike } | null {
  if (typeof document === 'undefined') return null;
  for (const selector of selectors) {
    if (!selector) continue;
    try {
      const matches = document.querySelectorAll<HTMLElement>(selector);
      for (const el of Array.from(matches)) {
        if (el.closest('[data-ntp-dock="true"]')) continue;
        const box = el.getBoundingClientRect();
        if (box.width > 0 && box.height > 0) {
          return {
            element: el,
            rect: {
              left: box.left,
              top: box.top,
              right: box.right,
              bottom: box.bottom,
              width: box.width,
              height: box.height,
            },
          };
        }
      }
    } catch {
      // Ignore invalid selector edge cases
    }
  }
  return null;
}

/**
 * Resolves a live viewport bounding rect for the first visible element matching `selectors`.
 * Resolves synchronously on render when `isOpen` flips to `true`, and attaches a ResizeObserver
 * plus resize/scroll listeners for live updates.
 */
export function usePopoverAnchorRect(
  isOpen: boolean,
  selectors: readonly string[]
): AnchorRectLike | null {
  const selectorKey = JSON.stringify(selectors);
  const stableSelectors = useMemo<string[]>(() => {
    try {
      const parsed = JSON.parse(selectorKey) as unknown;
      return Array.isArray(parsed) ? parsed.filter((s): s is string => typeof s === 'string') : [];
    } catch {
      return [];
    }
  }, [selectorKey]);

  const [state, setState] = useState<{ key: string; rect: AnchorRectLike | null }>(() => {
    if (!isOpen || typeof document === 'undefined') {
      return { key: '', rect: null };
    }
    return { key: selectorKey, rect: resolveAnchorRect(stableSelectors)?.rect ?? null };
  });

  const syncRect =
    isOpen && typeof document !== 'undefined'
      ? state.key === selectorKey
        ? state.rect
        : (resolveAnchorRect(stableSelectors)?.rect ?? null)
      : null;

  useLayoutEffect(() => {
    if (!isOpen || typeof document === 'undefined') {
      setState((prev) => (prev.key === '' && prev.rect === null ? prev : { key: '', rect: null }));
      return;
    }

    let observedEl: HTMLElement | null = null;
    let resizeObserver: ResizeObserver | null = null;

    const detachObserver = () => {
      if (resizeObserver) {
        resizeObserver.disconnect();
        resizeObserver = null;
      }
      observedEl = null;
    };

    const resolve = () => {
      const hit = resolveAnchorRect(stableSelectors);
      if (hit) {
        if (observedEl !== hit.element) {
          detachObserver();
          observedEl = hit.element;
          if (typeof ResizeObserver !== 'undefined') {
            resizeObserver = new ResizeObserver(() => {
              resolve();
            });
            resizeObserver.observe(hit.element);
          }
        }
        setState((prev) => {
          if (prev.key === selectorKey && sameRect(prev.rect, hit.rect)) {
            return prev;
          }
          return { key: selectorKey, rect: hit.rect };
        });
        return;
      }
      detachObserver();
      setState((prev) =>
        prev.key === selectorKey && prev.rect === null ? prev : { key: selectorKey, rect: null }
      );
    };

    resolve();
    window.addEventListener('resize', resolve);
    window.addEventListener('scroll', resolve, true);
    return () => {
      detachObserver();
      window.removeEventListener('resize', resolve);
      window.removeEventListener('scroll', resolve, true);
    };
  }, [isOpen, selectorKey, stableSelectors]);

  return syncRect;
}
