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

export type ControlCenterAnchorSource = 'vertical' | 'caption' | 'toolbar' | 'island' | 'zen' | null;

let lastControlCenterAnchorSource: ControlCenterAnchorSource = null;

export function setControlCenterAnchorSource(source: ControlCenterAnchorSource): void {
  lastControlCenterAnchorSource = source;
}

export function getControlCenterAnchorSource(): ControlCenterAnchorSource {
  return lastControlCenterAnchorSource;
}

/**
 * Resolves a live viewport bounding rect for the first visible element matching `selectors`.
 * Falls back to `null` in SSR or when no matching trigger is mounted (AnchoredPopover uses its fallback coordinates).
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

    const resolve = () => {
      for (const selector of selectors) {
        if (!selector) continue;
        try {
          const matches = document.querySelectorAll<HTMLElement>(selector);
          for (const el of Array.from(matches)) {
            const box = el.getBoundingClientRect();
            if (box.width > 0 && box.height > 0) {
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
      setRect(null);
    };

    resolve();
    window.addEventListener('resize', resolve);
    window.addEventListener('scroll', resolve, true);
    return () => {
      window.removeEventListener('resize', resolve);
      window.removeEventListener('scroll', resolve, true);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isOpen, selectorKey]);

  return rect;
}
