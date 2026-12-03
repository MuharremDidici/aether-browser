import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Crop, X } from 'lucide-react';
import type { ScreenshotClip } from '@shared/types';
import { useOverlay, useSettings, useTabsCore, useToast } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { isInternalUrl } from '../utils/format';

export interface RectLike {
  left: number;
  top: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
}

export function computeRegionClip(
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

export const RegionCaptureOverlay: React.FC<{
  viewportRef?: React.RefObject<HTMLElement | null>;
}> = ({ viewportRef }) => {
  const { api } = useSettings();
  const { activeTab, activeTabId } = useTabsCore();
  const { regionCaptureOpen, setRegionCaptureOpen, setLastScreenshot, setActivePopover } =
    useOverlay();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [drag, setDrag] = useState<DragState | null>(null);
  const [backdropUrl, setBackdropUrl] = useState<string | null>(null);
  const [backdropRect, setBackdropRect] = useState<RectLike | null>(null);
  const capturingRef = useRef(false);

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
      setDrag(null);
      setBackdropUrl(null);
      setBackdropRect(null);
      return;
    }

    setBackdropRect(measureContentRect());
    let active = true;

    if (activeTabId && activeTab && !isInternalUrl(activeTab.url)) {
      api.tabs
        .captureScreenshot(activeTabId, 'visible')
        .then((res) => {
          if (active && res?.ok && res.dataUrl) {
            setBackdropUrl(res.dataUrl);
          }
        })
        .catch(() => {});
    }

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        setDrag(null);
        setRegionCaptureOpen(false);
      }
    };

    window.addEventListener('keydown', onKeyDown, true);
    return () => {
      active = false;
      window.removeEventListener('keydown', onKeyDown, true);
    };
  }, [regionCaptureOpen, activeTabId, activeTab, api, measureContentRect, setRegionCaptureOpen]);

  const selectionRect = useMemo(() => {
    if (!drag) return null;
    const left = Math.min(drag.startX, drag.currentX);
    const top = Math.min(drag.startY, drag.currentY);
    const width = Math.abs(drag.currentX - drag.startX);
    const height = Math.abs(drag.currentY - drag.startY);
    return { left, top, width, height };
  }, [drag]);

  if (!regionCaptureOpen) return null;

  const handleMouseDown = (e: React.MouseEvent<HTMLDivElement>) => {
    if (e.button !== 0 || capturingRef.current) return;
    e.preventDefault();
    setDrag({
      startX: e.clientX,
      startY: e.clientY,
      currentX: e.clientX,
      currentY: e.clientY,
    });
  };

  const handleMouseMove = (e: React.MouseEvent<HTMLDivElement>) => {
    if (!drag) return;
    setDrag((prev) =>
      prev
        ? {
            ...prev,
            currentX: e.clientX,
            currentY: e.clientY,
          }
        : null
    );
  };

  const finalizeSelection = async () => {
    if (!drag || capturingRef.current) {
      setDrag(null);
      return;
    }

    const rect = {
      left: Math.min(drag.startX, drag.currentX),
      top: Math.min(drag.startY, drag.currentY),
      width: Math.abs(drag.currentX - drag.startX),
      height: Math.abs(drag.currentY - drag.startY),
    };

    setDrag(null);
    if (rect.width < 4 || rect.height < 4) {
      return;
    }

    capturingRef.current = true;
    const contentRect = measureContentRect();
    setRegionCaptureOpen(false);

    try {
      await new Promise<void>((resolve) => {
        window.requestAnimationFrame(() => {
          window.requestAnimationFrame(() => resolve());
        });
      });

      const clip = computeRegionClip(rect, contentRect);
      const res = await api.screenshot.capture('region', clip);
      if (res && res.ok) {
        setLastScreenshot(res);
        setActivePopover('screenshot');
        showToast(t('screenshot.savedToast'), 'success');
      } else {
        showToast(t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      capturingRef.current = false;
    }
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={t('screenshot.region')}
      data-aether-cutout="true"
      data-cutout-interactive="true"
      onMouseDown={handleMouseDown}
      onMouseMove={handleMouseMove}
      onMouseUp={() => void finalizeSelection()}
      className="fixed inset-0 z-50 cursor-crosshair select-none overflow-hidden"
    >
      {/* Frozen page snapshot beneath dim while WebView2 is hidden */}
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

      {/* Dim layer */}
      <div className="pointer-events-none fixed inset-0 bg-black/45" />

      {/* Top instruction & cancel bar */}
      <div
        onMouseDown={(e) => e.stopPropagation()}
        onMouseUp={(e) => e.stopPropagation()}
        className="fixed top-4 left-1/2 -translate-x-1/2 z-20 flex items-center gap-3 px-4 py-2 rounded-full bg-chrome-surface border border-chrome shadow-lg text-[12px] text-chrome cursor-default"
      >
        <Crop className="w-3.5 h-3.5 text-accent shrink-0" />
        <span className="font-medium">{t('screenshot.regionHint')}</span>
        <button
          type="button"
          onClick={() => {
            setDrag(null);
            setRegionCaptureOpen(false);
          }}
          className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-chrome-bg border border-chrome hover:border-accent text-[11px] font-semibold text-chrome"
        >
          <X className="w-3 h-3" />
          <span>{t('screenshot.regionCancel')}</span>
        </button>
      </div>

      {/* Live selection rectangle + W × H pill */}
      {selectionRect && selectionRect.width > 0 && selectionRect.height > 0 && (
        <div
          className="pointer-events-none fixed z-10 border-2 border-[var(--aether-accent)] bg-white/10"
          style={{
            left: selectionRect.left,
            top: selectionRect.top,
            width: selectionRect.width,
            height: selectionRect.height,
          }}
        >
          <div className="absolute -bottom-8 left-0 inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md bg-chrome-surface border border-chrome text-[11px] font-mono font-semibold text-chrome tabular-nums whitespace-nowrap shadow">
            <span>{t('screenshot.dimensions')}:</span>
            <span>
              {Math.round(selectionRect.width)} × {Math.round(selectionRect.height)}
            </span>
          </div>
        </div>
      )}
    </div>
  );
};

RegionCaptureOverlay.displayName = 'RegionCaptureOverlay';
