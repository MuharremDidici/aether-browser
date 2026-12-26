import React, { createContext, forwardRef, useCallback, useContext, useMemo, useRef } from 'react';
import { Check } from 'lucide-react';
import { AnchoredPopover, type AnchorRectLike } from '../AnchoredPopover';
import { ChromeIcon } from './ChromeIcon';

interface MenuContextValue {
  onClose: () => void;
}

const MenuContext = createContext<MenuContextValue | null>(null);

const MENU_ITEM_SELECTOR = [
  '[role="menuitem"]:not([disabled]):not([aria-disabled="true"])',
  '[role="menuitemcheckbox"]:not([disabled]):not([aria-disabled="true"])',
  '[role="menuitemradio"]:not([disabled]):not([aria-disabled="true"])',
].join(',');

export interface MenuPosition {
  x: number;
  y: number;
}

export interface MenuProps {
  isOpen: boolean;
  onClose: () => void;
  ariaLabel: string;
  anchorRef?: React.RefObject<HTMLElement | null>;
  anchorRect?: AnchorRectLike | null;
  /** Optional cursor coordinate anchor for context menus (converted into a zero-area anchor rect). */
  position?: MenuPosition | null;
  align?: 'start' | 'end' | 'center';
  side?: 'bottom' | 'top';
  offset?: number;
  widthClassName?: string;
  className?: string;
  bodyClassName?: string;
  footer?: React.ReactNode;
  autoFocus?: boolean;
  children: React.ReactNode;
}

function getFocusableMenuItems(container: HTMLElement | null): HTMLElement[] {
  if (!container) return [];
  return Array.from(container.querySelectorAll<HTMLElement>(MENU_ITEM_SELECTOR)).filter(
    (el) => !el.hasAttribute('disabled') && el.getAttribute('aria-disabled') !== 'true'
  );
}

/**
 * Canonical keyboard-accessible menu primitive built atop `AnchoredPopover` and `FloatingLayerPortal`.
 * Supports roving `ArrowUp` / `ArrowDown` / `Home` / `End` / `Escape` navigation and type-ahead focus.
 */
export const Menu: React.FC<MenuProps> = ({
  isOpen,
  onClose,
  ariaLabel,
  anchorRef,
  anchorRect,
  position,
  align = 'start',
  side = 'bottom',
  offset = 6,
  widthClassName = 'w-[240px] max-w-[calc(100vw-16px)]',
  className = '',
  bodyClassName = 'p-1.5 overflow-y-auto flex-1 min-h-0',
  footer,
  autoFocus = true,
  children,
}) => {
  const menuRef = useRef<HTMLDivElement>(null);

  const resolvedAnchorRect = useMemo<AnchorRectLike | null | undefined>(() => {
    if (anchorRect !== undefined) return anchorRect;
    if (position) {
      return {
        left: position.x,
        top: position.y,
        right: position.x,
        bottom: position.y,
        width: 0,
        height: 0,
      };
    }
    return undefined;
  }, [anchorRect, position]);

  const handleMenuKeyDown = useCallback(
    (e: React.KeyboardEvent<HTMLDivElement>) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        onClose();
        return;
      }

      const items = getFocusableMenuItems(menuRef.current);
      if (items.length === 0) return;

      const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      const currentIdx = active ? items.indexOf(active) : -1;

      if (e.key === 'ArrowDown') {
        e.preventDefault();
        const nextIdx = currentIdx < 0 ? 0 : (currentIdx + 1) % items.length;
        items[nextIdx]?.focus();
        return;
      }
      if (e.key === 'ArrowUp') {
        e.preventDefault();
        const prevIdx = currentIdx <= 0 ? items.length - 1 : currentIdx - 1;
        items[prevIdx]?.focus();
        return;
      }
      if (e.key === 'Home') {
        e.preventDefault();
        items[0]?.focus();
        return;
      }
      if (e.key === 'End') {
        e.preventDefault();
        items[items.length - 1]?.focus();
        return;
      }

      if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
        const needle = e.key.toLowerCase();
        const start = currentIdx >= 0 ? currentIdx + 1 : 0;
        for (let offsetIdx = 0; offsetIdx < items.length; offsetIdx += 1) {
          const candidate = items[(start + offsetIdx) % items.length];
          const text = candidate?.textContent?.trim().toLowerCase() ?? '';
          if (text.startsWith(needle)) {
            e.preventDefault();
            candidate?.focus();
            return;
          }
        }
      }
    },
    [onClose]
  );

  const menuCtx = useMemo<MenuContextValue>(() => ({ onClose }), [onClose]);

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={onClose}
      ariaLabel={ariaLabel}
      anchorRef={anchorRef}
      anchorRect={resolvedAnchorRect}
      align={align}
      side={side}
      offset={position ? 2 : offset}
      widthClassName={widthClassName}
      className={className}
      bodyClassName={bodyClassName}
      footer={footer}
      autoFocus={autoFocus}
    >
      <MenuContext.Provider value={menuCtx}>
        <div
          ref={menuRef}
          role="menu"
          aria-label={ariaLabel}
          tabIndex={-1}
          onKeyDown={handleMenuKeyDown}
          className="flex flex-col gap-0.5 focus-visible:outline-none"
        >
          {children}
        </div>
      </MenuContext.Provider>
    </AnchoredPopover>
  );
};

Menu.displayName = 'Menu';

export interface MenuItemProps
  extends Omit<React.ButtonHTMLAttributes<HTMLButtonElement>, 'onSelect'> {
  icon?: React.ReactNode;
  /** Optional right-aligned keyboard shortcut hint rendered in a tokenized `<kbd>` chip. */
  shortcut?: string;
  /** Semantic destructive tone for irreversible actions. */
  danger?: boolean;
  /** Optional toggle state; switches role to `menuitemcheckbox` and renders a check indicator. */
  checked?: boolean;
  /** Automatically dismisses the enclosing `Menu` after selection (default `true`). */
  closeOnSelect?: boolean;
  onSelect?: () => void;
}

export const MenuItem = forwardRef<HTMLButtonElement, MenuItemProps>(
  (
    {
      icon,
      shortcut,
      danger = false,
      checked,
      closeOnSelect = true,
      disabled = false,
      onSelect,
      onClick,
      className = '',
      children,
      role,
      ...rest
    },
    ref
  ) => {
    const menuCtx = useContext(MenuContext);
    const resolvedRole = role ?? (checked !== undefined ? 'menuitemcheckbox' : 'menuitem');

    const handleClick = (e: React.MouseEvent<HTMLButtonElement>) => {
      if (disabled) return;
      onClick?.(e);
      if (e.defaultPrevented) return;
      onSelect?.();
      if (closeOnSelect) {
        menuCtx?.onClose();
      }
    };

    const toneClass = danger
      ? 'text-status-danger-fg hover:bg-status-danger-bg focus-visible:bg-status-danger-bg'
      : 'text-chrome hover:bg-chrome-hover focus-visible:bg-chrome-hover';

    return (
      <button
        ref={ref}
        type="button"
        role={resolvedRole}
        aria-checked={checked !== undefined ? checked : undefined}
        disabled={disabled}
        onClick={handleClick}
        className={`aether-menu-item flex items-center gap-2.5 w-full px-2.5 py-1.5 rounded-ae-md text-caption text-start transition-[background-color,color] duration-ae-micro ease-ae-out focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent disabled:opacity-40 disabled:pointer-events-none ${toneClass} ${className}`.trim()}
        {...rest}
      >
        {icon !== undefined && (
          <span className="w-4 h-4 flex items-center justify-center shrink-0 text-current">
            {icon}
          </span>
        )}
        <span className="flex-1 min-w-0 truncate">{children}</span>
        {checked !== undefined && (
          <span className="w-3.5 h-3.5 flex items-center justify-center shrink-0 text-accent">
            {checked ? <ChromeIcon icon={Check} size={14} /> : null}
          </span>
        )}
        {shortcut && (
          <kbd className="aether-kbd ms-auto shrink-0" aria-hidden="true">
            {shortcut}
          </kbd>
        )}
      </button>
    );
  }
);

MenuItem.displayName = 'MenuItem';

export interface MenuDividerProps {
  className?: string;
}

export const MenuDivider: React.FC<MenuDividerProps> = ({ className = '' }) => (
  <hr role="separator" className={`my-1 border-0 border-t border-chrome ${className}`.trim()} />
);

MenuDivider.displayName = 'MenuDivider';

export interface MenuSectionLabelProps {
  children: React.ReactNode;
  className?: string;
}

export const MenuSectionLabel: React.FC<MenuSectionLabelProps> = ({
  children,
  className = '',
}) => (
  <div
    role="presentation"
    className={`px-2.5 pt-2 pb-1 text-micro font-semibold uppercase tracking-[0.06em] text-chrome-muted select-none ${className}`.trim()}
  >
    {children}
  </div>
);

MenuSectionLabel.displayName = 'MenuSectionLabel';
