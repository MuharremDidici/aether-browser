import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Copy, Crop, Download, Loader2, RotateCcw, X } from 'lucide-react';
import type { ScreenshotClip } from '@shared/types';
import { useActiveTab, useApi, useModalOverlayState, useOverlayActions, useToast } from '../store/useBrowserStore';
import { useScreenshotState } from '../store/providers/OverlayProviders';
import { useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { useLatestRef } from '../hooks/useLatestRef';
import { useModalInert } from '../hooks/useModalInert';
import { isInternalUrl } from '../utils/format';
import { logIgnoredError } from '../utils/logIgnoredError';

interface RectLike {
  left: number;
  top: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
}

function computeRegionClip(
  selection: { left: number; top: number; width: number; height: number },
  contentRect: RectLike | null
): ScreenshotClip {
  if (!contentRect || contentRect.width <= 0 || contentRect.height <= 0) {
    return {
      x: Math.max(0, Math.round(selection.left)),
      y: Math.max(0, Math.round(selection.top)),
      width: Math.max(1, Math.round(selection.width)),
      height: Math.max(1, Math.round(selection.height)),
    };
  }
  const clampedLeft = Math.max(
    contentRect.left,
    Math.min(selection.left, contentRect.right)
  );
  const clampedTop = Math.max(
    contentRect.top,
    Math.min(selection.top, contentRect.bottom)
  );
  const clampedRight = Math.max(
    clampedLeft,
    Math.min(selection.left + selection.width, contentRect.right)
  );
  const clampedBottom = Math.max(
    clampedTop,
    Math.min(selection.top + selection.height, contentRect.bottom)
  );
  return {
    x: Math.max(0, Math.round(clampedLeft - contentRect.left)),
    y: Math.max(0, Math.round(clampedTop - contentRect.top)),
    width: Math.max(1, Math.round(clampedRight - clampedLeft)),
    height: Math.max(1, Math.round(clampedBottom - clampedTop)),
  };
}

interface DragState {
  startX: number;
  startY: number;
  currentX: number;
  currentY: number;
}

interface SelectionBox {
  left: number;
  top: number;
  width: number;
  height: number;
}

export const RegionCaptureOverlay: React.FC<{
  viewportRef?: React.RefObject<HTMLElement | null>;
}> = ({ viewportRef }) => {
  const api = useApi();
  const { activeTab, activeTabId } = useActiveTab();
  const { regionCaptureOpen } = useModalOverlayState();
  const { setRegionCaptureOpen, setActivePopover } = useOverlayActions();
  const { setLastScreenshot } = useScreenshotState();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [drag, setDrag] = useState<DragState | null>(null);
  const [completedRect, setCompletedRect] = useState<SelectionBox | null>(null);
  const [backdropUrl, setBackdropUrl] = useState<string | null>(null);
  const [backdropRect, setBackdropRect] = useState<RectLike | null>(null);
  const [toolbarWidth, setToolbarWidth] = useState(280);
  const [busyAction, setBusyAction] = useState<'copy' | 'save' | null>(null);
  const [hidingForCapture, setHidingForCapture] = useState(false);
  const dialogRef = useRef<HTMLDivElement>(null);
  const toolbarRef = useRef<HTMLDivElement>(null);
  const mountedRef = useRef(true);
  const capturingRef = useRef(false);
  const dragRef = useLatestRef<DragState | null>(drag);
  const dragCleanupRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      dragCleanupRef.current?.();
    };
  }, []);

  useFocusTrap(regionCaptureOpen, dialogRef, {
    onEscape: () => {
      if (capturingRef.current) return;
      dragCleanupRef.current?.();
      setDrag(null);
      setCompletedRect(null);
      setRegionCaptureOpen(false);
    },
  });
  useModalInert(regionCaptureOpen, dialogRef);

  const measureContentRect = useCallback((): RectLike | null => {
    const el = viewportRef?.current;
    if (el) {
      const r = el.getBoundingClientRect();
      return {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
        width: r.width,
        height: r.height,
      };
    }
    if (typeof window === 'undefined') return null;
    const chromeTopRaw = getComputedStyle(document.documentElement).getPropertyValue(
      '--aether-chrome-top'
    );
    const chromeTop = parseFloat(chromeTopRaw) || 82;
    const height = Math.max(1, window.innerHeight - chromeTop);
    return {
      left: 0,
      top: chromeTop,
      right: window.innerWidth,
      bottom: window.innerHeight,
      width: window.innerWidth,
      height,
    };
  }, [viewportRef]);

  useEffect(() => {
    if (!regionCaptureOpen) {
      dragCleanupRef.current?.();
      dragRef.current = null;
      setDrag(null);
      setCompletedRect(null);
      setBackdropUrl(null);
      setBackdropRect(null);
      setBusyAction(null);
      setHidingForCapture(false);
      return;
    }

    setBackdropRect(measureContentRect());
    let active = true;

    const activeTabUrl = activeTab?.url ?? '';
    if (activeTabId && activeTabUrl && !isInternalUrl(activeTabUrl)) {
      api.tabs
        .captureScreenshot(activeTabId, 'visible')
        .then((res) => {
          if (active && res?.ok && res.dataUrl) {
            setBackdropUrl(res.dataUrl);
          }
        })
        .catch((err) => logIgnoredError('RegionCaptureOverlay.captureScreenshot', err));
    }

    const onResize = () => {
      setBackdropRect(measureContentRect());
    };

    window.addEventListener('resize', onResize);
    return () => {
      active = false;
      window.removeEventListener('resize', onResize);
    };
  }, [regionCaptureOpen, activeTabId, activeTab?.url, api, measureContentRect]);

  const activeSelection = useMemo<SelectionBox | null>(() => {
    if (drag) {
      return {
        left: Math.min(drag.startX, drag.currentX),
        top: Math.min(drag.startY, drag.currentY),
        width: Math.abs(drag.currentX - drag.startX),
        height: Math.abs(drag.currentY - drag.startY),
      };
    }
    return completedRect;
  }, [drag, completedRect]);

  useLayoutEffect(() => {
    if (!completedRect || drag) return;
    const w = toolbarRef.current?.offsetWidth;
    if (w && w > 0 && w !== toolbarWidth) {
      setToolbarWidth(w);
    }
  }, [completedRect, drag, toolbarWidth]);

  if (!regionCaptureOpen) return null;

  const clampPointerPoint = (x: number, y: number): { x: number; y: number } => {
    const bounds = backdropRect ?? measureContentRect();
    const minX = bounds ? bounds.left : 0;
    const minY = bounds ? bounds.top : 0;
    const maxX = bounds ? bounds.right : typeof window !== 'undefined' ? window.innerWidth : 1280;
    const maxY = bounds ? bounds.bottom : typeof window !== 'undefined' ? window.innerHeight : 800;
    return {
      x: Math.max(minX, Math.min(maxX, x)),
      y: Math.max(minY, Math.min(maxY, y)),
    };
  };

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || capturingRef.current || busyAction !== null || hidingForCapture) return;
    e.preventDefault();
    dragCleanupRef.current?.();

    const startPt = clampPointerPoint(e.clientX, e.clientY);
    const startX = startPt.x;
    const startY = startPt.y;
    const initialDrag: DragState = {
      startX,
      startY,
      currentX: startX,
      currentY: startY,
    };
    dragRef.current = initialDrag;
    setCompletedRect(null);
    setDrag(initialDrag);

    const targetEl = e.currentTarget;
    const pointerId = e.pointerId;
    try {
      targetEl.setPointerCapture?.(pointerId);
    } catch {
      // ignore synthetic events without active pointer
    }

    const cleanup = () => {
      window.removeEventListener('pointermove', onPointerMove, true);
      window.removeEventListener('pointerup', onPointerUp, true);
      window.removeEventListener('pointercancel', onPointerUp, true);
      window.removeEventListener('blur', onPointerUp);
      try {
        if (targetEl.hasPointerCapture?.(pointerId)) {
          targetEl.releasePointerCapture?.(pointerId);
        }
      } catch {
        // ignore
      }
      if (dragCleanupRef.current === cleanup) {
        dragCleanupRef.current = null;
      }
    };

    const onPointerMove = (ev: PointerEvent) => {
      const pt = clampPointerPoint(ev.clientX, ev.clientY);
      const next: DragState = {
        startX,
        startY,
        currentX: pt.x,
        currentY: pt.y,
      };
      dragRef.current = next;
      setDrag(next);
    };

    const onPointerUp = () => {
      cleanup();
      const current = dragRef.current;
      dragRef.current = null;
      setDrag(null);
      if (!current) return;
      const rect: SelectionBox = {
        left: Math.min(current.startX, current.currentX),
        top: Math.min(current.startY, current.currentY),
        width: Math.abs(current.currentX - current.startX),
        height: Math.abs(current.currentY - current.startY),
      };
      if (rect.width >= 4 && rect.height >= 4) {
        setCompletedRect(rect);
      }
    };

    dragCleanupRef.current = cleanup;
    window.addEventListener('pointermove', onPointerMove, true);
    window.addEventListener('pointerup', onPointerUp, true);
    window.addEventListener('pointercancel', onPointerUp, true);
    window.addEventListener('blur', onPointerUp);
  };

  const captureCompletedRegion = async (action: 'copy' | 'save') => {
    if (!completedRect || capturingRef.current) return;
    capturingRef.current = true;
    setBusyAction(action);
    setHidingForCapture(true);
    const contentRect = measureContentRect();
    const targetRect = completedRect;

    try {
      await new Promise<void>((resolve) => {
        window.requestAnimationFrame(() => {
          window.requestAnimationFrame(() => resolve());
        });
      });

      const clip = computeRegionClip(targetRect, contentRect);
      const res = await api.screenshot.capture('region', clip);
      if (!mountedRef.current) return;
      if (res && res.ok) {
        setLastScreenshot(res);
        if (action === 'copy') {
          let copied = false;
          try {
            if (res.dataUrl && typeof ClipboardItem !== 'undefined' && navigator.clipboard?.write) {
              const resp = await fetch(res.dataUrl);
              const blob = await resp.blob();
              await navigator.clipboard.write([
                new ClipboardItem({ [blob.type || 'image/png']: blob }),
              ]);
              copied = true;
            } else if ((res.savedPath || res.dataUrl) && navigator.clipboard?.writeText) {
              await navigator.clipboard.writeText(res.savedPath || res.dataUrl);
              copied = true;
            }
          } catch {
            if (res.savedPath && navigator.clipboard?.writeText) {
              try {
                await navigator.clipboard.writeText(res.savedPath);
                copied = true;
              } catch (err) {
                logIgnoredError('RegionCaptureOverlay.clipboardFallback', err);
              }
            }
          }
          if (!mountedRef.current) return;
          showToast(copied ? t('common.copied') : t('screenshot.savedToast'), copied ? 'success' : 'info');
        } else {
          setActivePopover('screenshot');
          showToast(t('screenshot.savedToast'), 'success');
        }
        setRegionCaptureOpen(false);
      } else {
        showToast(t('common.actionFailed'), 'error');
      }
    } catch {
      if (mountedRef.current) {
        showToast(t('common.actionFailed'), 'error');
      }
    } finally {
      capturingRef.current = false;
      if (mountedRef.current) {
        setBusyAction(null);
        setHidingForCapture(false);
      }
    }
  };

  const vw = typeof window !== 'undefined' ? window.innerWidth : 1280;
  const vh = typeof window !== 'undefined' ? window.innerHeight : 800;

  const hasSpotlight = Boolean(
    activeSelection && activeSelection.width > 0 && activeSelection.height > 0
  );

  // Edge-safe dimension pill & post-selection toolbar positioning
  const pillStyle = (() => {
    if (!activeSelection) return undefined;
    const placeAbove = activeSelection.top + activeSelection.height + 44 > vh;
    const top = placeAbove
      ? Math.max(8, activeSelection.top - 32)
      : Math.min(vh - 32, activeSelection.top + activeSelection.height + 8);
    const left = Math.max(8, Math.min(vw - 160, activeSelection.left));
    return { top: `${Math.round(top)}px`, left: `${Math.round(left)}px` };
  })();

  const toolbarStyle = (() => {
    if (!completedRect) return undefined;
    const toolbarHeight = 40;
    const measuredW = Math.min(toolbarWidth, Math.max(180, vw - 16));
    const spaceBelow = vh - (completedRect.top + completedRect.height);
    const top =
      spaceBelow >= toolbarHeight + 16
        ? completedRect.top + completedRect.height + 10
        : Math.max(56, completedRect.top - toolbarHeight - 10);
    const preferredLeft = completedRect.left + completedRect.width - measuredW;
    const left = Math.max(8, Math.min(vw - measuredW - 8, preferredLeft));
    return { top: `${Math.round(top)}px`, left: `${Math.round(left)}px` };
  })();

  return (
    <div
      ref={dialogRef}
      tabIndex={-1}
      role="dialog"
      aria-modal="true"
      aria-label={t('screenshot.region')}
      data-aether-cutout="true"
      data-cutout-interactive="true"
      onPointerDown={handlePointerDown}
      className={`fixed inset-0 z-modal isolate cursor-crosshair select-none overflow-hidden focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 ${
        hidingForCapture ? 'opacity-0 pointer-events-none' : ''
      }`}
    >
      {/* Frozen page snapshot beneath mask while WebView2 is hidden */}
      {backdropUrl && backdropRect && (
        <img
          src={backdropUrl}
          alt=""
          draggable={false}
          className="pointer-events-none fixed object-cover"
          style={{
            left: backdropRect.left,
            top: backdropRect.top,
            width: backdropRect.width,
            height: backdropRect.height,
          }}
        />
      )}

      {/* Full dim layer only when no spotlight selection box is visible */}
      {!hasSpotlight && <div className="pointer-events-none fixed inset-0 bg-black/[0.48]" />}

      {/* Top instruction & cancel bar */}
      <div
        onPointerDown={(e) => e.stopPropagation()}
        className="fixed top-4 left-1/2 -translate-x-1/2 z-[2] flex items-center gap-3 px-4 py-2 rounded-full bg-chrome-surface border border-chrome shadow-ae-flyout text-caption text-chrome cursor-default max-w-[calc(100vw-24px)]"
      >
        <Crop className="w-3.5 h-3.5 text-accent shrink-0" />
        <span className="font-medium truncate">{t('screenshot.regionHint')}</span>
        <button
          type="button"
          onClick={() => {
            setDrag(null);
            setCompletedRect(null);
            setRegionCaptureOpen(false);
          }}
          className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-chrome-bg border border-chrome hover:border-accent text-micro font-semibold text-chrome shrink-0"
        >
          <X className="w-3 h-3" />
          <span>{t('screenshot.regionCancel')}</span>
        </button>
      </div>

      {/* Live selection spotlight cutout (4 lightweight scrim rects + crisp border) */}
      {hasSpotlight && activeSelection && (
        <>
          <div
            aria-hidden="true"
            className="pointer-events-none fixed z-[1] bg-black/[0.48]"
            style={{
              left: 0,
              top: 0,
              right: 0,
              height: Math.max(0, activeSelection.top),
            }}
          />
          <div
            aria-hidden="true"
            className="pointer-events-none fixed z-[1] bg-black/[0.48]"
            style={{
              left: 0,
              top: activeSelection.top + activeSelection.height,
              right: 0,
              bottom: 0,
            }}
          />
          <div
            aria-hidden="true"
            className="pointer-events-none fixed z-[1] bg-black/[0.48]"
            style={{
              left: 0,
              top: activeSelection.top,
              width: Math.max(0, activeSelection.left),
              height: activeSelection.height,
            }}
          />
          <div
            aria-hidden="true"
            className="pointer-events-none fixed z-[1] bg-black/[0.48]"
            style={{
              left: activeSelection.left + activeSelection.width,
              top: activeSelection.top,
              right: 0,
              height: activeSelection.height,
            }}
          />
          <div
            className="pointer-events-none fixed z-[1] border-2 border-[var(--aether-accent)]"
            style={{
              left: activeSelection.left,
              top: activeSelection.top,
              width: activeSelection.width,
              height: activeSelection.height,
            }}
          />
        </>
      )}

      {/* Edge-safe dimension pill */}
      {hasSpotlight && activeSelection && pillStyle && (
        <div
          style={pillStyle}
          className="pointer-events-none fixed z-[2] inline-flex items-center gap-1.5 px-2.5 py-1 rounded-ae-md bg-chrome-surface border border-chrome text-micro font-mono font-semibold text-chrome tabular-nums whitespace-nowrap shadow-ae-rest"
        >
          <span>{t('screenshot.dimensions')}:</span>
          <span>
            {Math.round(activeSelection.width)} × {Math.round(activeSelection.height)}
          </span>
        </div>
      )}

      {/* Post-selection floating Copy / Save / Retake / Cancel toolbar */}
      {completedRect && !drag && toolbarStyle && (
        <div
          ref={toolbarRef}
          onPointerDown={(e) => e.stopPropagation()}
          style={toolbarStyle}
          className="fixed z-[3] flex items-center gap-1 p-1.5 rounded-ae-xl bg-chrome-surface border border-chrome shadow-ae-flyout cursor-default max-w-[calc(100vw-16px)]"
        >
          <button
            type="button"
            disabled={busyAction !== null}
            onClick={() => void captureCompletedRegion('copy')}
            className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-ae-lg bg-accent text-[var(--aether-accent-fg)] text-micro font-semibold hover:opacity-90 disabled:opacity-50"
          >
            {busyAction === 'copy' ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
            ) : (
              <Copy className="w-3.5 h-3.5" />
            )}
            <span>{t('common.copy')}</span>
          </button>
          <button
            type="button"
            disabled={busyAction !== null}
            onClick={() => void captureCompletedRegion('save')}
            className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-ae-lg bg-chrome-bg border border-chrome hover:border-accent text-micro font-medium text-chrome disabled:opacity-50"
          >
            {busyAction === 'save' ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
            ) : (
              <Download className="w-3.5 h-3.5" />
            )}
            <span>{t('common.save')}</span>
          </button>
          <button
            type="button"
            disabled={busyAction !== null}
            aria-label={t('common.reset')}
            title={t('common.reset')}
            onClick={() => setCompletedRect(null)}
            className="btn-ghost w-7 h-7"
          >
            <RotateCcw className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            aria-label={t('common.cancel')}
            title={t('common.cancel')}
            onClick={() => {
              setCompletedRect(null);
              setRegionCaptureOpen(false);
            }}
            className="btn-ghost w-7 h-7 hover:text-[var(--aether-danger-fg)]"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      )}
    </div>
  );
};

RegionCaptureOverlay.displayName = 'RegionCaptureOverlay';
