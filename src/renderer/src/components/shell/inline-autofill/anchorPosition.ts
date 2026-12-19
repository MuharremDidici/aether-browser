import type React from 'react';
import type { InlineAutofillAnchorRect } from '@shared/security-types';

const VIEWPORT_MARGIN = 12;
const ANCHOR_GAP = 6;
const MAX_CARD_WIDTH = 340;
const ESTIMATED_LOCKED_HEIGHT = 236;
const ESTIMATED_UNLOCKED_HEIGHT = 264;

export function getOriginFromUrl(raw?: string | null): string | null {
  if (!raw || typeof raw !== 'string') return null;
  try {
    const parsed = new URL(raw);
    if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
      return parsed.origin.toLowerCase();
    }
    return null;
  } catch {
    return null;
  }
}

export function isValidAnchorRect(
  rect?: InlineAutofillAnchorRect | null
): rect is InlineAutofillAnchorRect {
  if (!rect) return false;
  return (
    Number.isFinite(rect.x) &&
    Number.isFinite(rect.top) &&
    Number.isFinite(rect.y) &&
    Number.isFinite(rect.width) &&
    Number.isFinite(rect.height) &&
    rect.x >= -10_000 &&
    rect.x <= 50_000 &&
    rect.top >= -10_000 &&
    rect.top <= 50_000 &&
    rect.y >= -10_000 &&
    rect.y <= 50_000 &&
    rect.width >= 0 &&
    rect.width <= 50_000 &&
    rect.height >= 0 &&
    rect.height <= 50_000
  );
}

export interface ComputedAnchorPlacement {
  anchored: boolean;
  flippedAbove: boolean;
  style?: React.CSSProperties;
}

export function computeInlineAnchorStyle(
  anchorRect: InlineAutofillAnchorRect | undefined,
  options: {
    locked: boolean;
    viewportWidth?: number;
    viewportHeight?: number;
    isRtl?: boolean;
  }
): ComputedAnchorPlacement {
  if (!isValidAnchorRect(anchorRect)) {
    return { anchored: false, flippedAbove: false };
  }

  const vw =
    options.viewportWidth ?? (typeof window !== 'undefined' ? window.innerWidth : 1280);
  const vh =
    options.viewportHeight ?? (typeof window !== 'undefined' ? window.innerHeight : 720);
  const isRtl =
    options.isRtl ??
    (typeof document !== 'undefined' && document.documentElement?.dir === 'rtl');

  const cardWidth = Math.min(MAX_CARD_WIDTH, Math.max(220, vw - VIEWPORT_MARGIN * 2));
  const estHeight = options.locked ? ESTIMATED_LOCKED_HEIGHT : ESTIMATED_UNLOCKED_HEIGHT;

  const preferredLeft = isRtl ? anchorRect.x + anchorRect.width - cardWidth : anchorRect.x;
  const maxLeft = Math.max(VIEWPORT_MARGIN, vw - cardWidth - VIEWPORT_MARGIN);
  const left = Math.round(Math.min(maxLeft, Math.max(VIEWPORT_MARGIN, preferredLeft)));

  const belowTop = anchorRect.y + ANCHOR_GAP;
  const overflowsBottom = belowTop + estHeight > vh - VIEWPORT_MARGIN;
  const canFlipAbove = anchorRect.top - ANCHOR_GAP >= Math.min(estHeight, 120);

  if (overflowsBottom && canFlipAbove) {
    const bottom = Math.round(Math.max(VIEWPORT_MARGIN, vh - anchorRect.top + ANCHOR_GAP));
    return {
      anchored: true,
      flippedAbove: true,
      style: {
        position: 'fixed',
        width: `${cardWidth}px`,
        left: `${left}px`,
        bottom: `${bottom}px`,
        top: 'auto',
      },
    };
  }

  const clampedTop = Math.round(
    Math.min(Math.max(VIEWPORT_MARGIN, belowTop), Math.max(VIEWPORT_MARGIN, vh - VIEWPORT_MARGIN - 80))
  );
  return {
    anchored: true,
    flippedAbove: false,
    style: {
      position: 'fixed',
      width: `${cardWidth}px`,
      left: `${left}px`,
      top: `${clampedTop}px`,
      bottom: 'auto',
    },
  };
}
