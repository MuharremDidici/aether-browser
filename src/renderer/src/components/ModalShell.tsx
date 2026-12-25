import React, { useEffect, useId, useRef } from 'react';
import { X } from 'lucide-react';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { useOptionalI18n } from '../i18n';
import { FloatingLayerPortal } from './FloatingLayerPortal';

function useOptionalCloseLabel(): string {
  const i18n = useOptionalI18n();
  return i18n ? i18n.t('common.close') : 'Close';
}

const INERT_DEPTH_ATTR = 'data-aether-inert-depth';

export function markBackgroundInert(activeNode: HTMLElement): () => void {
  const marked: HTMLElement[] = [];
  let cursor: HTMLElement | null = activeNode;
  while (cursor && cursor !== document.body && cursor.parentElement) {
    const parent: HTMLElement = cursor.parentElement;
    for (const child of Array.from(parent.children)) {
      if (!(child instanceof HTMLElement)) continue;
      if (child === cursor) continue;
      const tag = child.tagName;
      if (tag === 'SCRIPT' || tag === 'STYLE' || tag === 'LINK') continue;
      const depth = Number(child.getAttribute(INERT_DEPTH_ATTR) ?? '0');
      child.setAttribute(INERT_DEPTH_ATTR, String(depth + 1));
      if (depth === 0) {
        child.setAttribute('inert', '');
      }
      marked.push(child);
    }
    cursor = parent;
  }
  return () => {
    for (const el of marked) {
      const depth = Number(el.getAttribute(INERT_DEPTH_ATTR) ?? '1') - 1;
      if (depth <= 0) {
        el.removeAttribute(INERT_DEPTH_ATTR);
        el.removeAttribute('inert');
      } else {
        el.setAttribute(INERT_DEPTH_ATTR, String(depth));
      }
    }
  };
}

interface ModalShellProps {
  isOpen: boolean;
  onClose: () => void;
  ariaLabel: string;
  role?: 'dialog' | 'alertdialog';
  title?: React.ReactNode;
  subtitle?: React.ReactNode;
  icon?: React.ReactNode;
  headerExtra?: React.ReactNode;
  footer?: React.ReactNode;
  closeLabel?: string;
  closeDisabled?: boolean;
  maxWidthClassName?: string;
  className?: string;
  overlayClassName?: string;
  scrim?: boolean;
  initialFocusRef?: React.RefObject<HTMLElement | null>;
  autoFocus?: boolean;
  children: React.ReactNode;
}

export const ModalShell: React.FC<ModalShellProps> = ({
  isOpen,
  onClose,
  ariaLabel,
  role = 'dialog',
  title,
  subtitle,
  icon,
  headerExtra,
  footer,
  closeLabel,
  closeDisabled = false,
  maxWidthClassName = 'max-w-md',
  className = '',
  overlayClassName = 'inset-0',
  scrim = true,
  initialFocusRef,
  autoFocus = true,
  children,
}) => {
  const defaultCloseLabel = useOptionalCloseLabel();
  const resolvedCloseLabel = closeLabel ?? defaultCloseLabel;
  const titleId = useId();
  const overlayRef = useRef<HTMLDivElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!isOpen || typeof window === 'undefined') return;
    window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
    const releaseInert = overlayRef.current
      ? markBackgroundInert(overlayRef.current)
      : undefined;
    return () => {
      releaseInert?.();
      window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
    };
  }, [isOpen]);

  useFocusTrap(isOpen, dialogRef, {
    onEscape: closeDisabled ? undefined : onClose,
    escapeDisabled: closeDisabled,
    initialFocusRef,
    autoFocus,
  });

  if (!isOpen) return null;

  const hasHeader = title !== undefined || icon !== undefined || headerExtra !== undefined;

  const modalNode = (
    <div
      ref={overlayRef}
      className={`fixed ${overlayClassName} z-modal flex items-center justify-center p-4 ${
        scrim ? 'bg-black/50' : ''
      }`}
      onMouseDown={(e) => {
        if (!closeDisabled && e.target === e.currentTarget) onClose();
      }}
    >
      <div
        ref={dialogRef}
        tabIndex={-1}
        role={role}
        aria-modal="true"
        aria-label={title !== undefined ? undefined : ariaLabel}
        aria-labelledby={title !== undefined ? titleId : undefined}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        onClick={(e) => e.stopPropagation()}
        className={`aether-pop-in surface-popover w-full ${maxWidthClassName} max-h-[calc(100vh-32px)] flex flex-col overflow-hidden rounded-ae-2xl bg-[var(--aether-tonal-surface-low)] border border-[var(--aether-border)] shadow-ae-modal focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)] ${className}`}
      >
        {hasHeader && (
          <div className="flex items-center justify-between gap-2.5 px-5 pt-4 pb-3 border-b border-[var(--aether-border)] shrink-0">
            <div className="flex items-center gap-2.5 min-w-0">
              {icon && <span className="shrink-0 flex items-center justify-center">{icon}</span>}
              <div className="min-w-0">
                {title !== undefined && (
                  <h2
                    id={titleId}
                    className="text-subhead font-semibold tracking-[-0.01em] leading-tight text-chrome truncate"
                  >
                    {title}
                  </h2>
                )}
                {subtitle !== undefined && (
                  <p className="text-micro text-chrome-muted truncate mt-0.5">{subtitle}</p>
                )}
              </div>
            </div>
            <div className="flex items-center gap-1.5 shrink-0">
              {headerExtra}
              <button
                type="button"
                aria-label={resolvedCloseLabel}
                disabled={closeDisabled}
                onClick={onClose}
                className="btn-ghost w-7 h-7 rounded-ae-md disabled:opacity-40 disabled:pointer-events-none"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
        )}
        <div className="overflow-y-auto flex-1 min-h-0">{children}</div>
        {footer && (
          <div className="px-5 py-3 border-t border-[var(--aether-border)] bg-[color-mix(in_srgb,var(--aether-tonal-surface)_65%,transparent)] shrink-0">
            {footer}
          </div>
        )}
      </div>
    </div>
  );

  return <FloatingLayerPortal>{modalNode}</FloatingLayerPortal>;
};
