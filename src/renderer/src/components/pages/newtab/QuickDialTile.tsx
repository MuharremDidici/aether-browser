import React from 'react';
import {
  ChevronLeft,
  ChevronRight,
  Edit2,
  Globe,
  MoreHorizontal,
  Trash2,
} from 'lucide-react';
import { getContrastTextColor } from '../../../utils/theme';
import type { QuickDial } from './ntpTypes';

interface QuickDialTileProps {
  dial: QuickDial;
  index: number;
  totalCount: number;
  faviconSrc: string | null;
  faviconFailed: boolean;
  hostLabel: string;
  menuOpen: boolean;
  isDragged: boolean;
  isDragOver: boolean;
  didDragRef: React.RefObject<boolean>;
  menuTriggerRef: (el: HTMLButtonElement | null) => void;
  menuRef: (el: HTMLDivElement | null) => void;
  onPointerDown: (e: React.PointerEvent<HTMLElement>, dial: QuickDial) => void;
  onOpenUrl: (url: string) => void;
  onCloseMenu: () => void;
  onToggleMenu: (id: string) => void;
  onMenuKeyDown: (e: React.KeyboardEvent<HTMLDivElement>) => void;
  onFaviconError: (id: string) => void;
  onEdit: (dial: QuickDial) => void;
  onReorder: (fromIndex: number, toIndex: number) => void;
  onRemove: (id: string, title: string) => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const QuickDialTile: React.FC<QuickDialTileProps> = React.memo(
  ({
    dial,
    index,
    totalCount,
    faviconSrc,
    faviconFailed,
    hostLabel,
    menuOpen,
    isDragged,
    isDragOver,
    didDragRef,
    menuTriggerRef,
    menuRef,
    onPointerDown,
    onOpenUrl,
    onCloseMenu,
    onToggleMenu,
    onMenuKeyDown,
    onFaviconError,
    onEdit,
    onReorder,
    onRemove,
    t,
  }) => {
    const showFavicon = Boolean(faviconSrc) && !faviconFailed;

    return (
      <div
        data-dial-id={dial.id}
        onPointerDown={(e) => onPointerDown(e, dial)}
        className={`group relative rounded-ae-lg bg-tonal-surface-low hover:bg-tonal-surface select-none transition-[background-color,transform,opacity] duration-ae-state ${
          menuOpen ? 'z-popover' : ''
        } ${isDragOver && !isDragged ? 'ring-2 ring-accent scale-[1.02]' : ''} ${
          isDragged ? 'opacity-45 scale-95' : ''
        }`}
      >
        <button
          type="button"
          aria-label={dial.title}
          onClick={() => {
            if (didDragRef.current) return;
            onCloseMenu();
            onOpenUrl(dial.url);
          }}
          className="w-full flex items-center gap-3 p-3 rounded-ae-lg cursor-pointer text-start focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent-ring)]"
        >
          <div className="flex items-center justify-center w-10 h-10 rounded-ae-md bg-tonal-surface shrink-0">
            {showFavicon && faviconSrc ? (
              <img
                src={faviconSrc}
                alt=""
                onError={() => onFaviconError(dial.id)}
                className="w-5 h-5 rounded-ae-xs object-contain"
              />
            ) : (
              <span
                className="flex items-center justify-center w-7 h-7 rounded-ae-sm font-semibold text-caption tracking-tight"
                style={{
                  backgroundColor: dial.color,
                  color: getContrastTextColor(dial.color),
                }}
              >
                {dial.badge || dial.title.charAt(0).toUpperCase() || (
                  <Globe className="w-4 h-4" />
                )}
              </span>
            )}
          </div>

          <div className="min-w-0 flex-1 pe-4">
            <div className="text-body font-semibold text-chrome truncate leading-tight">
              {dial.title}
            </div>
            <div className="text-caption font-mono text-chrome-muted truncate leading-tight mt-0.5">
              {hostLabel}
            </div>
          </div>
        </button>

        <button
          ref={menuTriggerRef}
          type="button"
          aria-label={`${t('newtab.shortcutActions')}: ${dial.title}`}
          aria-haspopup="menu"
          aria-expanded={menuOpen}
          title={t('newtab.shortcutActions')}
          onClick={(e) => {
            e.stopPropagation();
            onToggleMenu(dial.id);
          }}
          className={`absolute top-2 end-2 w-6 h-6 rounded-ae-sm bg-tonal-surface flex items-center justify-center transition-opacity hover:text-accent ${
            menuOpen
              ? 'opacity-100 text-accent'
              : 'opacity-0 sm:group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 text-chrome-muted'
          }`}
        >
          <MoreHorizontal className="w-3.5 h-3.5" />
        </button>

        {menuOpen && (
          <div
            ref={menuRef}
            role="menu"
            aria-label={dial.title}
            data-dial-menu="true"
            onKeyDown={onMenuKeyDown}
            onClick={(e) => e.stopPropagation()}
            className="surface-popover aether-pop-in absolute top-9 end-2 z-popover w-36 rounded-ae-md bg-chrome-elevated border border-chrome-strong py-1 text-caption"
          >
            <button
              type="button"
              role="menuitem"
              onClick={() => onEdit(dial)}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 text-start hover:bg-chrome-hover text-chrome"
            >
              <Edit2 className="w-3 h-3 text-chrome-muted" />
              <span>{t('common.edit')}</span>
            </button>
            {index > 0 && (
              <button
                type="button"
                role="menuitem"
                onClick={() => onReorder(index, index - 1)}
                className="w-full flex items-center gap-2 px-2.5 py-1.5 text-start hover:bg-chrome-hover text-chrome"
              >
                <ChevronLeft className="w-3 h-3 text-chrome-muted rtl:rotate-180" />
                <span>{t('newtab.moveLeft')}</span>
              </button>
            )}
            {index < totalCount - 1 && (
              <button
                type="button"
                role="menuitem"
                onClick={() => onReorder(index, index + 1)}
                className="w-full flex items-center gap-2 px-2.5 py-1.5 text-start hover:bg-chrome-hover text-chrome"
              >
                <ChevronRight className="w-3 h-3 text-chrome-muted rtl:rotate-180" />
                <span>{t('newtab.moveRight')}</span>
              </button>
            )}
            <button
              type="button"
              role="menuitem"
              onClick={() => onRemove(dial.id, dial.title)}
              className="w-full flex items-center gap-2 px-2.5 py-1.5 text-start hover:bg-status-danger-bg text-status-danger-fg"
            >
              <Trash2 className="w-3 h-3" />
              <span>{t('common.delete')}</span>
            </button>
          </div>
        )}
      </div>
    );
  }
);
QuickDialTile.displayName = 'QuickDialTile';
