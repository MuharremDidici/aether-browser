import React, { useEffect, useRef, useState } from 'react';
import { useSettingsCore } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';

export const MouseGestureOverlay: React.FC<{ isFullScreen: boolean }> = React.memo(
  ({ isFullScreen }) => {
    const { settings } = useSettingsCore();
    const { t } = useI18n();
    const tRef = useRef(t);
    tRef.current = t;
    const [gestureHud, setGestureHud] = useState<string | null>(null);
    const gestureRef = useRef<{
      active: boolean;
      startX: number;
      startY: number;
      seq: string;
      suppressContext: boolean;
    }>({ active: false, startX: 0, startY: 0, seq: '', suppressContext: false });

    useEffect(() => {
      if (!settings.mouseGesturesEnabled) {
        setGestureHud(null);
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
        if (seq === 'L') return tRef.current('gestures.back');
        if (seq === 'R') return tRef.current('gestures.forward');
        if (seq === 'U') return tRef.current('gestures.newTab');
        if (seq === 'DR') return tRef.current('gestures.closeTab');
        return null;
      };

      const resetGesture = () => {
        clearSuppressTimer();
        const g = gestureRef.current;
        if (!g.active && !g.suppressContext && !g.seq) return;
        g.active = false;
        g.seq = '';
        g.suppressContext = false;
        setGestureHud(null);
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
      };

      const onMouseMove = (e: MouseEvent) => {
        const g = gestureRef.current;
        if (!g.active) return;
        if ((e.buttons & 2) !== 2) {
          resetGesture();
          return;
        }
        const dx = e.clientX - g.startX;
        const dy = e.clientY - g.startY;
        if (Math.hypot(dx, dy) < THRESHOLD) return;

        const dir =
          Math.abs(dx) >= Math.abs(dy) ? (dx > 0 ? 'R' : 'L') : dy > 0 ? 'D' : 'U';
        if (!g.seq.endsWith(dir) && g.seq.length < 2) {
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

        if (g.suppressContext) {
          clearSuppressTimer();
          suppressResetTimer = setTimeout(() => {
            gestureRef.current.suppressContext = false;
            suppressResetTimer = null;
          }, 250);
        }

        if (seq === 'L') dispatchAction('nav.back');
        else if (seq === 'R') dispatchAction('nav.forward');
        else if (seq === 'U') dispatchAction('tab.new');
        else if (seq === 'DR') dispatchAction('tab.close');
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

    if (isFullScreen || !gestureHud) return null;
    return (
      <div
        data-aether-cutout="true"
        className="surface-popover fixed top-1/2 left-1/2 -translate-x-1/2 -translate-y-1/2 z-50 px-4 py-2 rounded-2xl bg-chrome-surface border border-accent text-[13px] font-semibold text-chrome pointer-events-none"
      >
        {gestureHud}
      </div>
    );
  }
);
MouseGestureOverlay.displayName = 'MouseGestureOverlay';

export default MouseGestureOverlay;
