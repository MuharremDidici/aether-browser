import React, { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { X } from 'lucide-react';
import { POPOVER_WIDTHS } from '@shared/generatedTokens';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { useOptionalI18n } from '../i18n';
import { FloatingLayerPortal } from './FloatingLayerPortal';
import { markBackgroundInert } from './ModalShell';

function useOptionalCloseLabel(): string {
  const i18n = useOptionalI18n();
  return i18n ? i18n.t('common.close') : 'Close';
}

export interface AnchorRectLike {
  left: number;
  top: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
}

type PopoverSize = keyof typeof POPOVER_WIDTHS;

interface AnchoredPopoverProps {
  isOpen: boolean;
  onClose: () => void;
  ariaLabel: string;
  anchorRef?: React.RefObject<HTMLElement | null>;
  anchorRect?: AnchorRectLike | null;
  align?: 'start' | 'end' | 'center';
  side?: 'bottom' | 'top';
  offset?: number;
  fallbackTop?: number;
  fallbackRight?: number;
  size?: PopoverSize;
  widthClassName?: string;
  className?: string;
  bodyClassName?: string;
  title?: React.ReactNode;
  subtitle?: React.ReactNode;
  icon?: React.ReactNode;
  headerExtra?: React.ReactNode;
  footer?: React.ReactNode;
  closeLabel?: string;
  initialFocusRef?: React.RefObject<HTMLElement | null>;
  autoFocus?: boolean;
  children: React.ReactNode;
}

const VIEWPORT_MARGIN = 8;

const POPOVER_SIZE_WIDTH_CLASS: Record<PopoverSize, string> = {
  sm: 'w-[320px] max-w-[calc(100vw-16px)]',
  md: 'w-[356px] max-w-[calc(100vw-16px)]',
  lg: 'w-[384px] max-w-[calc(100vw-16px)]',
};

function estimatePanelWidth(widthClassName: string, size: PopoverSize): number {
  const match = widthClassName.match(/\bw-\[(\d+)px\]/);
  if (match) {
    const parsed = Number(match[1]);
    if (Number.isFinite(parsed) && parsed > 0) return parsed;
  }
  return POPOVER_WIDTHS[size];
}

function estimatePanelHeight(viewportHeight: number): number {
  const maxFit = Math.max(160, viewportHeight - VIEWPORT_MARGIN * 2);
  return Math.round(Math.min(maxFit, Math.max(280, Math.min(480, viewportHeight * 0.6))));
}

function computeInitialCoords(params: {
  anchor: AnchorRectLike | null;
  panelWidth: number;
  align: 'start' | 'end' | 'center';
  side: 'bottom' | 'top';
  offset: number;
}): { top: number; left: number; maxHeight: number } | null {
  if (!params.anchor || typeof window === 'undefined') return null;
  const viewportWidth = window.innerWidth || 1280;
  const viewportHeight = window.innerHeight || 800;
  return computeAnchoredPosition({
    anchor: params.anchor,
    panelWidth: params.panelWidth,
    panelHeight: estimatePanelHeight(viewportHeight),
    viewportWidth,
    viewportHeight,
    align: params.align,
    side: params.side,
    offset: params.offset,
  });
}

function computeAnchoredPosition(params: {
  anchor: AnchorRectLike;
  panelWidth: number;
  panelHeight: number;
  viewportWidth: number;
  viewportHeight: number;
  align: 'start' | 'end' | 'center';
  side: 'bottom' | 'top';
  offset: number;
}): { top: number; left: number; maxHeight: number } {
  const { anchor, panelWidth, panelHeight, viewportWidth, viewportHeight, align, side, offset } =
    params;

  const isRtl =
    typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
  const effectiveAlign =
    isRtl && align === 'start'
      ? 'end'
      : isRtl && align === 'end'
        ? 'start'
        : align;

  let left = anchor.left;
  if (effectiveAlign === 'end') {
    left = anchor.right - panelWidth;
  } else if (effectiveAlign === 'center') {
    left = anchor.left + anchor.width / 2 - panelWidth / 2;
  }

  const maxLeft = Math.max(VIEWPORT_MARGIN, viewportWidth - panelWidth - VIEWPORT_MARGIN);
  left = Math.max(VIEWPORT_MARGIN, Math.min(maxLeft, left));

  const spaceBelow = viewportHeight - anchor.bottom - offset - VIEWPORT_MARGIN;
  const spaceAbove = anchor.top - offset - VIEWPORT_MARGIN;

  let resolvedSide = side;
  if (side === 'bottom' && panelHeight > spaceBelow && spaceAbove > spaceBelow) {
    resolvedSide = 'top';
  } else if (side === 'top' && panelHeight > spaceAbove && spaceBelow > spaceAbove) {
    resolvedSide = 'bottom';
  }

  const availableSpace = Math.max(80, resolvedSide === 'bottom' ? spaceBelow : spaceAbove);
  const clampedHeight = Math.min(panelHeight, availableSpace);

  let top =
    resolvedSide === 'bottom'
      ? anchor.bottom + offset
      : anchor.top - offset - clampedHeight;

  const maxTop = Math.max(VIEWPORT_MARGIN, viewportHeight - clampedHeight - VIEWPORT_MARGIN);
  top = Math.max(VIEWPORT_MARGIN, Math.min(maxTop, top));

  const maxViewportFit = Math.max(80, viewportHeight - top - VIEWPORT_MARGIN);
  const computedMaxHeight =
    resolvedSide === 'bottom'
      ? Math.min(viewportHeight - VIEWPORT_MARGIN * 2, maxViewportFit)
      : Math.min(availableSpace, maxViewportFit);
  const minFloor = Math.min(160, availableSpace, maxViewportFit);

  return {
    top: Math.round(top),
    left: Math.round(left),
    maxHeight: Math.round(Math.max(minFloor, computedMaxHeight)),
  };
}

export const AnchoredPopover: React.FC<AnchoredPopoverProps> = ({
  isOpen,
  onClose,
  ariaLabel,
  anchorRef,
  anchorRect,
  align = 'end',
  side = 'bottom',
  offset = 6,
  fallbackTop = 84,
  fallbackRight = 12,
  size = 'sm',
  widthClassName,
  className = '',
  bodyClassName = 'overflow-y-auto flex-1 min-h-0',
  title,
  subtitle,
  icon,
  headerExtra,
  footer,
  closeLabel,
  initialFocusRef,
  autoFocus = true,
  children,
}) => {
  const resolvedWidthClassName = widthClassName ?? POPOVER_SIZE_WIDTH_CLASS[size];
  const defaultCloseLabel = useOptionalCloseLabel();
  const resolvedCloseLabel = closeLabel ?? defaultCloseLabel;
  const titleId = useId();
  const overlayRef = useRef<HTMLDivElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const lastCoordsRef = useRef<{ top: number; left: number; maxHeight: number } | null>(null);
  const [coords, setCoords] = useState<{ top: number; left: number; maxHeight: number } | null>(
    null
  );

  useEffect(() => {
    if (!isOpen || typeof window === 'undefined') return;
    const releaseInert = overlayRef.current
      ? markBackgroundInert(overlayRef.current)
      : undefined;
    return () => {
      releaseInert?.();
      window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
    };
  }, [isOpen]);

  useFocusTrap(isOpen, panelRef, {
    onEscape: onClose,
    initialFocusRef,
    autoFocus,
  });

  const hasAnchorRect = Boolean(anchorRect);
  const anchorLeft = anchorRect?.left ?? 0;
  const anchorTop = anchorRect?.top ?? 0;
  const anchorRight = anchorRect?.right ?? 0;
  const anchorBottom = anchorRect?.bottom ?? 0;
  const anchorWidth = anchorRect?.width ?? 0;
  const anchorHeight = anchorRect?.height ?? 0;

  useLayoutEffect(() => {
    if (!isOpen || typeof window === 'undefined') {
      lastCoordsRef.current = null;
      setCoords(null);
      return;
    }

    const stableAnchorRect: AnchorRectLike | null = hasAnchorRect
      ? {
          left: anchorLeft,
          top: anchorTop,
          right: anchorRight,
          bottom: anchorBottom,
          width: anchorWidth,
          height: anchorHeight,
        }
      : null;

    let fallbackRafId = 0;

    const commitCoords = (next: { top: number; left: number; maxHeight: number }) => {
      const prev = lastCoordsRef.current;
      if (
        prev &&
        prev.top === next.top &&
        prev.left === next.left &&
        prev.maxHeight === next.maxHeight
      ) {
        return;
      }
      lastCoordsRef.current = next;
      setCoords(next);
    };

    const commitFallbackCoords = (panel: HTMLElement | null) => {
      const vw = window.innerWidth || 1280;
      const vh = window.innerHeight || 800;
      const panelW = panel?.offsetWidth || POPOVER_WIDTHS[size];
      const clampedFallbackTop = Math.max(VIEWPORT_MARGIN, fallbackTop);
      const isRtl =
        typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
      commitCoords({
        top: Math.round(clampedFallbackTop),
        left: Math.round(
          isRtl
            ? Math.max(VIEWPORT_MARGIN, fallbackRight)
            : Math.max(VIEWPORT_MARGIN, vw - panelW - fallbackRight)
        ),
        maxHeight: Math.round(Math.max(160, vh - clampedFallbackTop - VIEWPORT_MARGIN)),
      });
    };

    const updatePosition = () => {
      const panel = panelRef.current;
      const rect = stableAnchorRect ?? anchorRef?.current?.getBoundingClientRect() ?? null;
      const vw = window.innerWidth || 1280;
      const vh = window.innerHeight || 800;

      if (!rect || !panel) {
        // When anchorRect === null, parent usePopoverAnchorRect runs right after this layout effect.
        // Defer fallback positioning by 1 animation frame so we never flash fallback coords or emit duplicate IPC.
        if (anchorRect === null && panel && !lastCoordsRef.current) {
          if (!fallbackRafId) {
            fallbackRafId = window.requestAnimationFrame(() => {
              fallbackRafId = 0;
              if (!lastCoordsRef.current) {
                commitFallbackCoords(panelRef.current);
              }
            });
          }
          return;
        }
        commitFallbackCoords(panel);
        return;
      }

      if (fallbackRafId) {
        window.cancelAnimationFrame(fallbackRafId);
        fallbackRafId = 0;
      }

      const panelRect = panel.getBoundingClientRect();
      const next = computeAnchoredPosition({
        anchor: rect,
        panelWidth: panelRect.width || estimatePanelWidth(resolvedWidthClassName, size),
        panelHeight: panelRect.height || estimatePanelHeight(vh),
        viewportWidth: vw,
        viewportHeight: vh,
        align,
        side,
        offset,
      });
      commitCoords(next);
    };

    updatePosition();
    const panel = panelRef.current;
    const anchorEl = anchorRef?.current ?? null;
    const ro =
      typeof ResizeObserver !== 'undefined'
        ? new ResizeObserver(() => updatePosition())
        : null;
    if (ro && panel) ro.observe(panel);
    if (ro && anchorEl) ro.observe(anchorEl);
    const onTransitionEnd = () => updatePosition();
    const visualViewport = window.visualViewport;
    anchorEl?.addEventListener('transitionend', onTransitionEnd);
    visualViewport?.addEventListener('resize', updatePosition);
    window.addEventListener('resize', updatePosition);
    return () => {
      if (fallbackRafId) window.cancelAnimationFrame(fallbackRafId);
      ro?.disconnect();
      anchorEl?.removeEventListener('transitionend', onTransitionEnd);
      visualViewport?.removeEventListener('resize', updatePosition);
      window.removeEventListener('resize', updatePosition);
    };
  }, [
    isOpen,
    hasAnchorRect,
    anchorRect,
    anchorLeft,
    anchorTop,
    anchorRight,
    anchorBottom,
    anchorWidth,
    anchorHeight,
    anchorRef,
    align,
    side,
    offset,
    fallbackTop,
    fallbackRight,
    size,
    resolvedWidthClassName,
  ]);

  // Notify OverlayCutoutSync AFTER React commits updated `coords` (`top/left/maxHeight`) to DOM.
  useLayoutEffect(() => {
    if (!isOpen || !coords || typeof window === 'undefined') return;
    window.dispatchEvent(new CustomEvent('aether:sync-cutouts-now'));
  }, [isOpen, coords]);

  if (!isOpen) return null;

  const hasHeader = title !== undefined || icon !== undefined || headerExtra !== undefined;
  const syncAnchor: AnchorRectLike | null =
    anchorRect ??
    (typeof window !== 'undefined' ? (anchorRef?.current?.getBoundingClientRect() ?? null) : null);
  const effectiveCoords =
    coords ??
    computeInitialCoords({
      anchor: syncAnchor,
      panelWidth: estimatePanelWidth(resolvedWidthClassName, size),
      align,
      side,
      offset,
    });

  const content = (
    <div
      ref={overlayRef}
      className="fixed inset-0 z-popover"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        ref={panelRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-label={title !== undefined ? undefined : ariaLabel}
        aria-labelledby={title !== undefined ? titleId : undefined}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        onClick={(e) => e.stopPropagation()}
        style={
          effectiveCoords
            ? {
                position: 'fixed',
                top: `${effectiveCoords.top}px`,
                left: `${effectiveCoords.left}px`,
                maxHeight: `${effectiveCoords.maxHeight}px`,
              }
            : {
                position: 'fixed',
                top: `${fallbackTop}px`,
                insetInlineEnd: `${fallbackRight}px`,
                maxHeight: 'calc(100vh - 16px)',
                opacity: 0,
                pointerEvents: 'none',
              }
        }
        className={`aether-pop-in aether-glass-popover flex flex-col overflow-hidden rounded-ae-2xl bg-tonal-surface-low focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent ${resolvedWidthClassName} ${className}`}
      >
        {hasHeader && (
          <div className="flex items-center justify-between gap-2.5 px-4 pt-3.5 pb-3 border-b border-chrome shrink-0">
            <div className="flex items-center gap-2.5 min-w-0">
              {icon && (
                <span className="shrink-0 flex items-center justify-center">{icon}</span>
              )}
              <div className="min-w-0">
                {title !== undefined && (
                  <div
                    id={titleId}
                    className="text-subhead font-semibold leading-tight tracking-[-0.01em] text-chrome truncate"
                  >
                    {title}
                  </div>
                )}
                {subtitle !== undefined && (
                  <div className="text-micro text-chrome-muted truncate mt-0.5">{subtitle}</div>
                )}
              </div>
            </div>
            <div className="flex items-center gap-1 shrink-0">
              {headerExtra}
              <button
                type="button"
                aria-label={resolvedCloseLabel}
                onClick={onClose}
                className="btn-ghost w-7 h-7 rounded-ae-md"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
        )}
        <div className={bodyClassName}>{children}</div>
        {footer && (
          <div className="px-4 py-3 border-t border-chrome bg-tonal-surface shrink-0">
            {footer}
          </div>
        )}
      </div>
    </div>
  );

  return <FloatingLayerPortal>{content}</FloatingLayerPortal>;
};
