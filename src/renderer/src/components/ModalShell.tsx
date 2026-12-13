import React, { useEffect, useRef } from 'react';
import { createPortal } from 'react-dom';
import { X } from 'lucide-react';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { useI18n } from '../i18n';

function useOptionalCloseLabel(): string {
  try {
    const { t } = useI18n();
    return t('common.close');
  } catch {
    return 'Close';
  }
}

export interface ModalShellProps {
  isOpen: boolean;
  onClose: () => void;
  ariaLabel: string;
  title?: React.ReactNode;
  subtitle?: React.ReactNode;
  icon?: React.ReactNode;
  headerExtra?: React.ReactNode;
  footer?: React.ReactNode;
  closeLabel?: string;
  maxWidthClassName?: string;
  className?: string;
  scrim?: boolean;
  initialFocusRef?: React.RefObject<HTMLElement | null>;
  autoFocus?: boolean;
  children: React.ReactNode;
}

export const ModalShell: React.FC<ModalShellProps> = ({
  isOpen,
  onClose,
  ariaLabel,
  title,
  subtitle,
  icon,
  headerExtra,
  footer,
  closeLabel,
  maxWidthClassName = 'max-w-md',
  className = '',
  scrim = false,
  initialFocusRef,
  autoFocus = true,
  children,
}) => {
  const defaultCloseLabel = useOptionalCloseLabel();
  const resolvedCloseLabel = closeLabel ?? defaultCloseLabel;
  const dialogRef = useRef<HTMLDivElement>(null);

  useFocusTrap(isOpen, dialogRef, {
    onEscape: onClose,
    initialFocusRef: initialFocusRef ?? dialogRef,
    autoFocus,
  });

  useEffect(() => {
    if (!isOpen || typeof window === 'undefined') return;
    window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
    return () => {
      window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
    };
  }, [isOpen]);

  if (!isOpen) return null;

  const hasHeader = title !== undefined || icon !== undefined || headerExtra !== undefined;

  const modalNode = (
    <div
      className={`fixed inset-0 z-50 flex items-center justify-center p-4 ${
        scrim ? 'bg-black/50' : ''
      }`}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        ref={dialogRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-label={ariaLabel}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        onClick={(e) => e.stopPropagation()}
        className={`aether-pop-in surface-popover w-full ${maxWidthClassName} max-h-[calc(100vh-32px)] flex flex-col overflow-hidden rounded-2xl bg-chrome-surface border border-chrome-strong outline-none ${className}`}
      >
        {hasHeader && (
          <div className="flex items-center justify-between gap-2.5 px-5 pt-4 pb-3 border-b border-chrome shrink-0">
            <div className="flex items-center gap-2.5 min-w-0">
              {icon && <span className="shrink-0 flex items-center justify-center">{icon}</span>}
              <div className="min-w-0">
                {title !== undefined && (
                  <h2 className="text-[15px] font-semibold tracking-[-0.01em] leading-tight text-chrome truncate">
                    {title}
                  </h2>
                )}
                {subtitle !== undefined && (
                  <p className="text-[11.5px] text-chrome-muted truncate mt-0.5">{subtitle}</p>
                )}
              </div>
            </div>
            <div className="flex items-center gap-1 shrink-0">
              {headerExtra}
              <button
                type="button"
                aria-label={resolvedCloseLabel}
                onClick={onClose}
                className="btn-ghost w-7 h-7"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
        )}
        <div className="overflow-y-auto flex-1 min-h-0">{children}</div>
        {footer && (
          <div className="px-5 py-3 border-t border-chrome bg-chrome-bg/50 shrink-0">
            {footer}
          </div>
        )}
      </div>
    </div>
  );

  if (typeof document !== 'undefined') {
    const floatingLayer = document.getElementById('aether-floating-layer');
    if (floatingLayer) {
      return createPortal(modalNode, floatingLayer);
    }
  }
  return modalNode;
};
