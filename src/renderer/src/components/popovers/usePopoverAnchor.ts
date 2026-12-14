import { useLayoutEffect, useState } from 'react';
import type { AnchorRectLike } from '../AnchoredPopover';

/**
 * Escapes an attribute value for safe use inside CSS `[attr="value"]` selectors.
 */
export function escapeCssAttrValue(value: string): string {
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

/**
 * Resolves a live viewport bounding rect for the first visible element matching `selectors`.
 * Attaches a ResizeObserver to the matched element and skips NTP dock triggers so chrome
 * popovers never anchor to New Tab bottom dock buttons on aria-label collisions.
 */
export function usePopoverAnchorRect(
  isOpen: boolean,
  selectors: readonly string[]
): AnchorRectLike | null {
  const [rect, setRect] = useState<AnchorRectLike | null>(null);
  const selectorKey = selectors.join('|');

  useLayoutEffect(() => {
    if (!isOpen || typeof document === 'undefined') {
      setRect(null);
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
      for (const selector of selectors) {
        if (!selector) continue;
        try {
          const matches = document.querySelectorAll<HTMLElement>(selector);
          for (const el of Array.from(matches)) {
            if (el.closest('[data-ntp-dock="true"]')) continue;
            const box = el.getBoundingClientRect();
            if (box.width > 0 && box.height > 0) {
              if (observedEl !== el) {
                detachObserver();
                observedEl = el;
                if (typeof ResizeObserver !== 'undefined') {
                  resizeObserver = new ResizeObserver(() => {
                    resolve();
                  });
                  resizeObserver.observe(el);
                }
              }
              setRect((prev) => {
                if (
                  prev &&
                  prev.left === box.left &&
                  prev.top === box.top &&
                  prev.right === box.right &&
                  prev.bottom === box.bottom &&
                  prev.width === box.width &&
                  prev.height === box.height
                ) {
                  return prev;
                }
                return {
                  left: box.left,
                  top: box.top,
                  right: box.right,
                  bottom: box.bottom,
                  width: box.width,
                  height: box.height,
                };
              });
              return;
            }
          }
        } catch {
          // Ignore invalid selector edge cases
        }
      }
      detachObserver();
      setRect(null);
    };

    resolve();
    window.addEventListener('resize', resolve);
    window.addEventListener('scroll', resolve, true);
    return () => {
      detachObserver();
      window.removeEventListener('resize', resolve);
      window.removeEventListener('scroll', resolve, true);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isOpen, selectorKey]);

  return rect;
}
