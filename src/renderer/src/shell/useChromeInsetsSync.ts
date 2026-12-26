import { useCallback, useEffect, useRef, useState } from 'react';
import type React from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { ChromeLayoutInsets } from '@shared/types';
import { useLatestRef } from '../hooks/useLatestRef';
import { fireAndForgetIpc } from '../utils/ipcHelpers';

interface StageRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

function measureVisibleElementRect(
  cacheRef: React.MutableRefObject<HTMLElement | null>,
  selector: string,
  checkVisibility = false
): StageRect | null {
  let el = cacheRef.current;
  if (!el || !el.isConnected) {
    el = document.querySelector<HTMLElement>(selector);
    cacheRef.current = el;
  }
  if (!el) return null;
  if (checkVisibility && typeof window !== 'undefined' && typeof window.getComputedStyle === 'function') {
    const style = window.getComputedStyle(el);
    if (style.display === 'none' || style.visibility === 'hidden') {
      return null;
    }
  }
  const r = el.getBoundingClientRect();
  if (r.width <= 0 || r.height <= 0) return null;
  return {
    x: Math.round(r.left),
    y: Math.round(r.top),
    width: Math.round(r.width),
    height: Math.round(r.height),
  };
}

function rectSig(rect: StageRect | null): string {
  return rect ? `${rect.x},${rect.y},${rect.width},${rect.height}` : 'none';
}

export interface UseChromeInsetsSyncOptions {
  api: AetherAPI;
  viewportRef: React.RefObject<HTMLDivElement | null>;
  viewportEl: HTMLDivElement | null;
  isFullScreen: boolean;
  useFramedCanvas: boolean;
  glanceOpen: boolean;
  triggers: ReadonlyArray<unknown>;
}

export interface UseChromeInsetsSyncResult {
  viewportLeft: number;
  scheduleSyncInsetsRef: React.MutableRefObject<() => void>;
}

/**
 * Measures the native WebView2 stage viewport plus optional caption button,
 * docked sidebar app stage, and Glance preview frame rects, pushing deduplicated
 * `ChromeLayoutInsets` updates to Rust.
 */
export function useChromeInsetsSync({
  api,
  viewportRef,
  viewportEl,
  isFullScreen,
  useFramedCanvas,
  glanceOpen,
  triggers,
}: UseChromeInsetsSyncOptions): UseChromeInsetsSyncResult {
  const maxButtonElRef = useRef<HTMLElement | null>(null);
  const sidebarStageElRef = useRef<HTMLElement | null>(null);
  const glanceStageElRef = useRef<HTMLElement | null>(null);
  const [viewportLeft, setViewportLeft] = useState(0);
  const viewportLeftRef = useRef(0);
  const lastInsetsSigRef = useRef<string>('');
  const isFullScreenRef = useLatestRef(isFullScreen);
  const useFramedCanvasRef = useLatestRef(useFramedCanvas);
  const glanceOpenRef = useLatestRef(glanceOpen);

  const syncInsets = useCallback(() => {
    if (isFullScreenRef.current) {
      document.documentElement?.style?.setProperty?.('--aether-chrome-top', '0px');
      document.documentElement?.style?.setProperty?.('--aether-left-offset', '0px');
      if (viewportLeftRef.current !== 0) {
        viewportLeftRef.current = 0;
        setViewportLeft(0);
      }
      const fsSig = '0,0,0,0,0,none,none,none';
      if (lastInsetsSigRef.current === fsSig) return;
      lastInsetsSigRef.current = fsSig;
      const fsPayload: ChromeLayoutInsets = {
        top: 0,
        left: 0,
        right: 0,
        bottom: 0,
        cornerRadius: 0,
        maxButtonRect: null,
        sidebarStageRect: null,
        glanceStageRect: null,
      };
      fireAndForgetIpc(api.window.setInsets(fsPayload), { label: 'App.setInsetsFullscreen' });
      return;
    }
    if (document.hidden || window.innerWidth === 0 || window.innerHeight === 0) return;
    const el = viewportRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const top = Math.round(rect.top);
    const left = Math.round(rect.left);
    document.documentElement?.style?.setProperty?.('--aether-chrome-top', `${top}px`);
    document.documentElement?.style?.setProperty?.('--aether-left-offset', `${left}px`);
    if (viewportLeftRef.current !== left) {
      viewportLeftRef.current = left;
      setViewportLeft(left);
    }
    const right = Math.max(0, Math.round(window.innerWidth - rect.right));
    const bottom = Math.max(0, Math.round(window.innerHeight - rect.bottom));
    const cornerRadius = useFramedCanvasRef.current ? 12 : 0;
    const maxButtonRect = measureVisibleElementRect(
      maxButtonElRef,
      '[data-aether-max-button="true"]'
    );
    const sidebarStageRect = measureVisibleElementRect(
      sidebarStageElRef,
      '[data-aether-sidebar-app-stage="true"]'
    );
    const glanceStageRect = glanceOpenRef.current
      ? measureVisibleElementRect(glanceStageElRef, '[data-aether-glance-frame="true"]', true)
      : null;

    const sig = `${top},${left},${right},${bottom},${cornerRadius},${rectSig(
      maxButtonRect
    )},${rectSig(sidebarStageRect)},${rectSig(glanceStageRect)}`;
    if (sig === lastInsetsSigRef.current) return;
    lastInsetsSigRef.current = sig;
    const payload: ChromeLayoutInsets = {
      top,
      left,
      right,
      bottom,
      cornerRadius,
      maxButtonRect,
      sidebarStageRect,
      glanceStageRect,
    };
    fireAndForgetIpc(api.window.setInsets(payload), { label: 'App.setInsets' });
  }, [api, viewportRef, isFullScreenRef, useFramedCanvasRef, glanceOpenRef]);

  const scheduleSyncInsetsRef = useRef<() => void>(() => {});
  useEffect(() => {
    const el = viewportEl;
    if (!el) return;
    let raf = 0;
    const onSyncInsets = () => {
      if (raf) return;
      raf = window.requestAnimationFrame(() => {
        raf = 0;
        syncInsets();
      });
    };
    scheduleSyncInsetsRef.current = onSyncInsets;
    onSyncInsets();
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(onSyncInsets) : null;
    ro?.observe(el);
    window.addEventListener('resize', onSyncInsets);
    window.addEventListener('aether:sync-insets', onSyncInsets);
    document.addEventListener('visibilitychange', onSyncInsets);
    return () => {
      if (raf) window.cancelAnimationFrame(raf);
      scheduleSyncInsetsRef.current = () => {};
      ro?.disconnect();
      window.removeEventListener('resize', onSyncInsets);
      window.removeEventListener('aether:sync-insets', onSyncInsets);
      document.removeEventListener('visibilitychange', onSyncInsets);
    };
  }, [syncInsets, viewportEl]);

  const triggerSig = triggers.map((item) => String(item ?? '')).join('\u0001');
  useEffect(() => {
    scheduleSyncInsetsRef.current();
  }, [triggerSig]);

  return { viewportLeft, scheduleSyncInsetsRef };
}
