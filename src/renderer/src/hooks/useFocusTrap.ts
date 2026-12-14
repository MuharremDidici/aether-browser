import { useEffect, useRef, type RefObject } from 'react';

const FOCUSABLE_SELECTOR = [
  'a[href]',
  'button:not([disabled])',
  'input:not([disabled]):not([type="hidden"])',
  'select:not([disabled])',
  'textarea:not([disabled])',
  '[contenteditable]:not([contenteditable="false"])',
  'details > summary:first-of-type',
  '[tabindex]:not([tabindex="-1"])',
].join(',');

const activeTrapStack: symbol[] = [];

/**
 * Returns true when at least one focus trap is currently mounted and active.
 * Used by global keydown handlers (e.g. App.tsx) to defer Escape handling to the active dialog/trap.
 */
export function hasActiveFocusTrap(): boolean {
  return activeTrapStack.length > 0;
}

function getFocusableElements(container: HTMLElement): HTMLElement[] {
  const nodes = Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR));
  return nodes.filter((el) => {
    if (el.hasAttribute('disabled') || el.getAttribute('aria-hidden') === 'true' || el.hasAttribute('inert')) {
      return false;
    }
    if (typeof el.closest === 'function' && el.closest('[aria-hidden="true"], [inert]')) {
      return false;
    }
    if (typeof window !== 'undefined' && typeof window.getComputedStyle === 'function') {
      const style = window.getComputedStyle(el);
      if (
        style.display === 'none' ||
        style.visibility === 'hidden' ||
        style.visibility === 'collapse'
      ) {
        return false;
      }
      if (el === document.activeElement) return true;
      if (el.offsetParent !== null) return true;
      if (style.position === 'fixed') return true;
      if (typeof el.getClientRects === 'function' && el.getClientRects().length > 0) return true;
      return false;
    }
    if (el === document.activeElement) return true;
    return el.offsetParent !== null;
  });
}

export interface UseFocusTrapOptions {
  /** Optional element to focus first instead of the first focusable descendant. */
  initialFocusRef?: RefObject<HTMLElement | null>;
  /** Optional Escape handler invoked when Escape is pressed while the trap is active. */
  onEscape?: () => void;
  /** When true, Escape still calls preventDefault/stopPropagation on the topmost trap without invoking onEscape. */
  escapeDisabled?: boolean;
  /** Set false if focus is already managed elsewhere (e.g. Omnibox dropdown). */
  autoFocus?: boolean;
}

/**
 * Traps Tab/Shift+Tab keyboard focus inside `containerRef` while `isOpen` is true,
 * and restores focus to the previously focused element when closed.
 */
export function useFocusTrap(
  isOpen: boolean,
  containerRef: RefObject<HTMLElement | null>,
  options: UseFocusTrapOptions = {}
): void {
  const { initialFocusRef, onEscape, escapeDisabled = false, autoFocus = true } = options;
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const wasOpenRef = useRef(false);
  const restoreRafIdRef = useRef<number>(0);
  const onEscapeRef = useRef(onEscape);
  onEscapeRef.current = onEscape;
  const escapeDisabledRef = useRef(escapeDisabled);
  escapeDisabledRef.current = escapeDisabled;
  const initialFocusRefRef = useRef(initialFocusRef);
  initialFocusRefRef.current = initialFocusRef;
  const autoFocusRef = useRef(autoFocus);
  autoFocusRef.current = autoFocus;

  useEffect(() => {
    if (!isOpen) {
      wasOpenRef.current = false;
      return;
    }

    const trapId = Symbol('focus-trap');
    activeTrapStack.push(trapId);

    if (restoreRafIdRef.current) {
      window.cancelAnimationFrame(restoreRafIdRef.current);
      restoreRafIdRef.current = 0;
    }

    if (!wasOpenRef.current) {
      wasOpenRef.current = true;
      previousFocusRef.current =
        document.activeElement instanceof HTMLElement ? document.activeElement : null;
    }

    let rafId = 0;
    if (autoFocusRef.current) {
      rafId = window.requestAnimationFrame(() => {
        const container = containerRef.current;
        if (!container) return;
        const preferred = initialFocusRefRef.current?.current;
        if (preferred && container.contains(preferred)) {
          preferred.focus();
          return;
        }
        if (container.contains(document.activeElement)) return;
        const focusables = getFocusableElements(container);
        if (focusables.length > 0) {
          focusables[0]?.focus();
        } else {
          if (!container.hasAttribute('tabindex')) {
            container.setAttribute('tabindex', '-1');
          }
          container.focus();
        }
      });
    }

    const onKeyDown = (e: KeyboardEvent) => {
      if (activeTrapStack[activeTrapStack.length - 1] !== trapId) return;
      if (e.isComposing || e.defaultPrevented) return;
      const container = containerRef.current;
      if (!container) return;

      if (e.key === 'Escape') {
        if (escapeDisabledRef.current) {
          e.preventDefault();
          e.stopPropagation();
          return;
        }
        if (onEscapeRef.current) {
          e.preventDefault();
          e.stopPropagation();
          onEscapeRef.current();
          return;
        }
      }

      if (e.key !== 'Tab') return;

      const focusables = getFocusableElements(container);
      if (focusables.length === 0) {
        e.preventDefault();
        return;
      }

      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      if (!first || !last) {
        e.preventDefault();
        return;
      }
      const active = document.activeElement as HTMLElement | null;

      if (e.shiftKey) {
        if (!active || !container.contains(active) || active === first) {
          e.preventDefault();
          last.focus();
        }
      } else {
        if (!active || !container.contains(active) || active === last) {
          e.preventDefault();
          first.focus();
        }
      }
    };

    window.addEventListener('keydown', onKeyDown, false);
    return () => {
      const stackIdx = activeTrapStack.lastIndexOf(trapId);
      if (stackIdx !== -1) {
        activeTrapStack.splice(stackIdx, 1);
      }
      if (rafId) window.cancelAnimationFrame(rafId);
      window.removeEventListener('keydown', onKeyDown, false);
      wasOpenRef.current = false;
      const prev = previousFocusRef.current;
      previousFocusRef.current = null;
      const trappedContainer = containerRef.current;
      if (prev && prev.isConnected) {
        restoreRafIdRef.current = window.requestAnimationFrame(() => {
          restoreRafIdRef.current = 0;
          if (!prev.isConnected) return;
          const active = document.activeElement;
          // Do not yank focus back if focus intentionally moved into a newly opened overlay/input
          const focusInsideOldContainer =
            Boolean(trappedContainer && active && trappedContainer.contains(active));
          const focusLostToBody =
            !active || active === document.body || active === document.documentElement;
          if (focusInsideOldContainer || focusLostToBody) {
            prev.focus();
          }
        });
      }
    };
  }, [isOpen, containerRef]);
}
