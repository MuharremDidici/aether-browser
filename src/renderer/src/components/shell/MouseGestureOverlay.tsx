import React, { useEffect, useMemo, useRef, useState } from 'react';
import { KEYBOARD_SHORTCUTS } from '@shared/constants';
import type { BrowserSettings } from '@shared/types';
import { useSettingsCore } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';

type ExtendedGestureSettings = BrowserSettings & {
  gestureTrailEnabled?: boolean;
};

const DEFAULT_GESTURE_BINDINGS: Record<string, string> = {
  L: 'nav.back',
  R: 'nav.forward',
  U: 'tab.new',
  DR: 'tab.close',
  D: 'nav.reload',
  RL: 'tab.reopen',
};

const MAX_GESTURE_SEGMENTS = 4;
const MAX_TRAIL_POINTS = 64;

export const MouseGestureOverlay: React.FC<{ isFullScreen: boolean }> = React.memo(
  ({ isFullScreen }) => {
    const { settings } = useSettingsCore();
    const { t } = useI18n();
    const tRef = useRef(t);
    tRef.current = t;
    const [gestureHud, setGestureHud] = useState<string | null>(null);
    const [trailPoints, setTrailPoints] = useState<Array<{ x: number; y: number }>>([]);
    const extSettings = settings as ExtendedGestureSettings;
    const trailAllowed =
      extSettings.gestureTrailEnabled !== false && settings.eco?.mode !== 'ultra-eco';
    const trailAllowedRef = useRef(trailAllowed);
    trailAllowedRef.current = trailAllowed;

    const effectiveBindings = useMemo(() => {
      const merged: Record<string, string> = { ...DEFAULT_GESTURE_BINDINGS };
      for (const [rawSeq, rawAction] of Object.entries(settings.gestureBindings ?? {})) {
        const seq = rawSeq.trim().toUpperCase().replace(/[^LRUD]/g, '');
        if (!seq || seq.length > MAX_GESTURE_SEGMENTS) continue;
        if (typeof rawAction === 'string') {
          if (rawAction.trim() === '') {
            delete merged[seq];
          } else {
            merged[seq] = rawAction.trim();
          }
        }
      }
      return merged;
    }, [settings.gestureBindings]);
    const bindingsRef = useRef(effectiveBindings);
    bindingsRef.current = effectiveBindings;

    const gestureRef = useRef<{
      active: boolean;
      startX: number;
      startY: number;
      seq: string;
      suppressContext: boolean;
    }>({ active: false, startX: 0, startY: 0, seq: '', suppressContext: false });

    useEffect(() => {
      if (!trailAllowed) {
        setTrailPoints([]);
      }
    }, [trailAllowed]);

    useEffect(() => {
      if (!settings.mouseGesturesEnabled) {
        setGestureHud(null);
        setTrailPoints([]);
        return;
      }

      const THRESHOLD = 48;
      let suppressResetTimer: ReturnType<typeof setTimeout> | null = null;
      const clearSuppressTimer = () => {
        if (suppressResetTimer !== null) {
          clearTimeout(suppressResetTimer);
          suppressResetTimer = null;
        }
      };
      const labelForSeq = (seq: string): string | null => {
        const actionId = bindingsRef.current[seq];
        if (!actionId) return null;
        if (actionId === 'nav.back') return tRef.current('gestures.back');
        if (actionId === 'nav.forward') return tRef.current('gestures.forward');
        if (actionId === 'tab.new') return tRef.current('gestures.newTab');
        if (actionId === 'tab.close') return tRef.current('gestures.closeTab');
        const sc = KEYBOARD_SHORTCUTS.find((item) => item.id === actionId);
        return sc ? `${seq} · ${sc.label}` : `${seq} · ${actionId}`;
      };

      const resetGesture = () => {
        clearSuppressTimer();
        const g = gestureRef.current;
        if (!g.active && !g.suppressContext && !g.seq) return;
        g.active = false;
        g.seq = '';
        g.suppressContext = false;
        setGestureHud(null);
        setTrailPoints([]);
      };

      const isEditableEventTarget = (target: EventTarget | null): boolean => {
        if (!target || typeof (target as HTMLElement).tagName !== 'string') return false;
        const el = target as HTMLElement;
        if (
          el.tagName === 'INPUT' ||
          el.tagName === 'TEXTAREA' ||
          el.tagName === 'SELECT' ||
          el.isContentEditable
        ) {
          return true;
        }
        const ce = el.getAttribute?.('contenteditable');
        if (ce !== null && ce !== 'false') return true;
        return Boolean(
          el.closest?.('input, textarea, select, [contenteditable=""], [contenteditable="true"]')
        );
      };

      const onMouseDown = (e: MouseEvent) => {
        if (e.button !== 2) return;
        if (isEditableEventTarget(e.target)) return;
        clearSuppressTimer();
        gestureRef.current = {
          active: true,
          startX: e.clientX,
          startY: e.clientY,
          seq: '',
          suppressContext: false,
        };
        if (trailAllowedRef.current) {
          setTrailPoints([{ x: e.clientX, y: e.clientY }]);
        }
      };

      const onMouseMove = (e: MouseEvent) => {
        const g = gestureRef.current;
        if (!g.active) return;
        if ((e.buttons & 2) !== 2) {
          resetGesture();
          return;
        }
        if (trailAllowedRef.current) {
          setTrailPoints((prev) => {
            const last = prev[prev.length - 1];
            if (last && Math.hypot(e.clientX - last.x, e.clientY - last.y) < 6) {
              return prev;
            }
            return [...prev.slice(-(MAX_TRAIL_POINTS - 1)), { x: e.clientX, y: e.clientY }];
          });
        }
        const dx = e.clientX - g.startX;
        const dy = e.clientY - g.startY;
        if (Math.hypot(dx, dy) < THRESHOLD) return;

        const dir =
          Math.abs(dx) >= Math.abs(dy) ? (dx > 0 ? 'R' : 'L') : dy > 0 ? 'D' : 'U';
        if (!g.seq.endsWith(dir) && g.seq.length < MAX_GESTURE_SEGMENTS) {
          g.seq += dir;
          g.suppressContext = true;
        }
        g.startX = e.clientX;
        g.startY = e.clientY;
        const lbl = labelForSeq(g.seq);
        setGestureHud(lbl ?? g.seq);
      };

      const dispatchAction = (shortcutId: string) => {
        window.dispatchEvent(new CustomEvent('aether:run-shortcut', { detail: shortcutId }));
      };

      const onMouseUp = (e: MouseEvent) => {
        if (e.button !== 2) return;
        const g = gestureRef.current;
        if (!g.active) return;
        g.active = false;
        const seq = g.seq;
        g.seq = '';
        setGestureHud(null);
        setTrailPoints([]);

        if (g.suppressContext) {
          clearSuppressTimer();
          suppressResetTimer = setTimeout(() => {
            gestureRef.current.suppressContext = false;
            suppressResetTimer = null;
          }, 250);
        }

        const actionId = bindingsRef.current[seq];
        if (actionId) {
          dispatchAction(actionId);
        }
      };

      const onContextMenu = (e: MouseEvent) => {
        if (gestureRef.current.suppressContext) {
          e.preventDefault();
          clearSuppressTimer();
          gestureRef.current.suppressContext = false;
        }
      };

      window.addEventListener('mousedown', onMouseDown);
      window.addEventListener('mousemove', onMouseMove);
      window.addEventListener('mouseup', onMouseUp);
      window.addEventListener('contextmenu', onContextMenu);
      window.addEventListener('blur', resetGesture);
      window.addEventListener('pointercancel', resetGesture);
      return () => {
        window.removeEventListener('mousedown', onMouseDown);
        window.removeEventListener('mousemove', onMouseMove);
        window.removeEventListener('mouseup', onMouseUp);
        window.removeEventListener('contextmenu', onContextMenu);
        window.removeEventListener('blur', resetGesture);
        window.removeEventListener('pointercancel', resetGesture);
        resetGesture();
      };
    }, [settings.mouseGesturesEnabled]);

    if (isFullScreen || (!gestureHud && (!trailAllowed || trailPoints.length < 2))) return null;
    const pointsAttr = trailPoints.map((pt) => `${pt.x},${pt.y}`).join(' ');
    return (
      <>
        {trailAllowed && trailPoints.length >= 2 && (
          <svg
            data-testid="gesture-trail-svg"
            aria-hidden="true"
            className="fixed inset-0 w-full h-full pointer-events-none z-chromeOverlay"
          >
            <polyline
              fill="none"
              stroke="var(--aether-accent, #6366f1)"
              strokeWidth="3"
              strokeLinecap="round"
              strokeLinejoin="round"
              strokeOpacity="0.75"
              points={pointsAttr}
            />
          </svg>
        )}
        {gestureHud && (
          <div
            data-aether-cutout="true"
            className="surface-popover fixed top-1/2 left-1/2 -translate-x-1/2 -translate-y-1/2 z-chromeOverlay px-4 py-2 rounded-ae-2xl bg-chrome-surface border border-accent text-body font-semibold text-chrome pointer-events-none"
          >
            {gestureHud}
          </div>
        )}
      </>
    );
  }
);
MouseGestureOverlay.displayName = 'MouseGestureOverlay';

export default MouseGestureOverlay;
