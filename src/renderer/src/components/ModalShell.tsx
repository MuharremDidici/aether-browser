import React, { useEffect, useRef } from 'react';
import { X } from 'lucide-react';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { useI18n } from '../i18n';
import { FloatingLayerPortal } from './FloatingLayerPortal';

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
  scrim = false,
  initialFocusRef,
  autoFocus = true,
  children,
}) => {
  const defaultCloseLabel = useOptionalCloseLabel();
  const resolvedCloseLabel = closeLabel ?? defaultCloseLabel;
  const dialogRef = useRef<HTMLDivElement>(null);

  useFocusTrap(isOpen, dialogRef, {
    onEscape: closeDisabled ? undefined : onClose,
    escapeDisabled: closeDisabled,
    initialFocusRef,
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
      className={`fixed ${overlayClassName} z-50 flex items-center justify-center p-4 ${
        scrim ? 'bg-black/50' : ''
      }`}
      onMouseDown={(e) => {
        if (!closeDisabled && e.target === e.currentTarget) onClose();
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
        className={`aether-pop-in surface-popover w-full ${maxWidthClassName} max-h-[calc(100vh-32px)] flex flex-col overflow-hidden rounded-[18px] bg-[var(--aether-tonal-surface-low)] border border-[var(--aether-border)] shadow-[var(--aether-shadow-modal)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)] ${className}`}
      >
        {hasHeader && (
          <div className="flex items-center justify-between gap-2.5 px-5 pt-4 pb-3 border-b border-[var(--aether-border)] shrink-0">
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
            <div className="flex items-center gap-1.5 shrink-0">
              {headerExtra}
              <button
                type="button"
                aria-label={resolvedCloseLabel}
                disabled={closeDisabled}
                onClick={onClose}
                className="w-7 h-7 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome shadow-[var(--aether-shadow-rest)] flex items-center justify-center transition-colors disabled:opacity-40 disabled:pointer-events-none"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
        )}
        <div className="overflow-y-auto flex-1 min-h-0">{children}</div>
        {footer && (
          <div className="px-5 py-3 border-t border-[var(--aether-border)] bg-[var(--aether-tonal-surface)]/65 shrink-0">
            {footer}
          </div>
        )}
      </div>
    </div>
  );

  return <FloatingLayerPortal>{modalNode}</FloatingLayerPortal>;
};
