import React, { useEffect, useState } from 'react';
import { Loader2, Moon, Pin, Sparkles, Volume2, VolumeX, X } from 'lucide-react';
import type { Tab } from '@shared/types';
import { getHostname } from '../utils/format';
import { useI18n } from '../i18n';

interface TabItemProps {
  tab: Tab;
  isActive: boolean;
  isInSplit: boolean;
  variant: 'horizontal' | 'vertical';
  tabIndex?: number;
  collapsed?: boolean;
  favoriteTile?: boolean;
  reducedMotion?: boolean;
  groupColorHex?: string;
  islandColorHex?: string;
  workspaceColorHex?: string;
  onActivate: (tabId: string) => void;
  onClose: (tabId: string) => void;
  onToggleMute: (tabId: string) => void;
  onContextMenu: (e: React.MouseEvent, tabId: string) => void;
  onPointerDownTab?: (e: React.PointerEvent<HTMLDivElement>, tab: Tab) => void;
  isDragging?: boolean;
  dropIndicator?: 'before' | 'after' | null;
  onHoverStart?: (tab: Tab, rect: DOMRect) => void;
  onHoverEnd?: (tabId: string) => void;
}

const FALLBACK_PALETTE = [
  '#6366f1',
  '#10b981',
  '#06b6d4',
  '#8b5cf6',
  '#f59e0b',
  '#ec4899',
  '#14b8a6',
  '#f97316',
];

function getDeterministicBadge(url: string, title: string): { letter: string; color: string } {
  const host = getHostname(url).replace(/^www\./i, '');
  const seed = host || title || 'A';
  let hash = 0;
  for (let i = 0; i < seed.length; i++) {
    hash = (hash * 31 + seed.charCodeAt(i)) | 0;
  }
  const color = FALLBACK_PALETTE[Math.abs(hash) % FALLBACK_PALETTE.length];
  const letter = (seed.charAt(0) || 'A').toUpperCase();
  return { letter, color };
}

export const TabItem: React.FC<TabItemProps> = React.memo(
  ({
    tab,
    isActive,
    isInSplit,
    variant,
    tabIndex = 0,
    collapsed = false,
    favoriteTile = false,
    reducedMotion = false,
    groupColorHex,
    islandColorHex,
    workspaceColorHex,
    onActivate,
    onClose,
    onToggleMute,
    onContextMenu,
    onPointerDownTab,
    isDragging = false,
    dropIndicator = null,
    onHoverStart,
    onHoverEnd,
  }) => {
    const { t } = useI18n();
    const [faviconFailed, setFaviconFailed] = useState(false);

    // Reset favicon error state whenever tab.favicon updates on navigation
    useEffect(() => {
      setFaviconFailed(false);
    }, [tab.favicon]);

    const title = tab.title || (tab.url.startsWith('aether://') ? 'Aether' : tab.url) || t('tabs.newTab');
    const isSleeping = Boolean(tab.isHibernated || tab.isSuspended);
    const accentLineColor = groupColorHex || islandColorHex || workspaceColorHex;

    const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
      if (e.button === 1 && !tab.isPinned) {
        e.preventDefault();
        return;
      }
      if (e.button !== 0) return;
      const target = e.target as HTMLElement | null;
      if (target?.closest('button, .tab-action-btn')) return;
      if (!isActive) {
        onActivate(tab.id);
      }
      onPointerDownTab?.(e, tab);
    };

    const handleAuxClick = (e: React.MouseEvent) => {
      if (e.button === 1 && !tab.isPinned) {
        e.preventDefault();
        onClose(tab.id);
      }
    };

    const handleMouseEnter = (e: React.MouseEvent<HTMLDivElement>) => {
      onHoverStart?.(tab, e.currentTarget.getBoundingClientRect());
    };

    const handleMouseLeave = () => {
      onHoverEnd?.(tab.id);
    };

    const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
      if (e.target !== e.currentTarget) return;
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        onActivate(tab.id);
      }
    };

    const renderIcon = () => {
      if (tab.isLoading) {
        return (
          <Loader2
            className={`w-3.5 h-3.5 text-accent ${reducedMotion ? '' : 'animate-spin'}`}
          />
        );
      }
      if (tab.isHibernated) {
        return <Moon className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />;
      }
      if (tab.url.startsWith('aether://')) {
        return <Sparkles className="w-3.5 h-3.5 text-accent" />;
      }
      if (tab.favicon && !faviconFailed) {
        return (
          <img
            src={tab.favicon}
            alt=""
            className={`w-3.5 h-3.5 rounded-sm object-contain ${tab.isSuspended ? 'opacity-65' : ''}`}
            loading="lazy"
            onError={() => setFaviconFailed(true)}
          />
        );
      }
      const badge = getDeterministicBadge(tab.url, title);
      return (
        <span
          className="flex items-center justify-center w-4 h-4 rounded-[4px] text-[9px] font-bold text-white leading-none"
          style={{ backgroundColor: badge.color }}
        >
          {badge.letter}
        </span>
      );
    };

    if (variant === 'horizontal') {
      return (
        <div
          role="tab"
          tabIndex={tabIndex}
          aria-selected={isActive}
          aria-label={title}
          data-tab-id={tab.id}
          data-tab-pinned={tab.isPinned ? 'true' : 'false'}
          onKeyDown={handleKeyDown}
          onPointerDown={handlePointerDown}
          onAuxClick={handleAuxClick}
          onMouseEnter={handleMouseEnter}
          onMouseLeave={handleMouseLeave}
          onContextMenu={(e) => onContextMenu(e, tab.id)}
          className={`app-no-drag group relative flex items-center gap-1.5 px-2.5 cursor-pointer transition-colors shrink-0 overflow-hidden ${
            tab.isPinned ? 'w-9 justify-center px-0' : 'min-w-[76px] max-w-[220px] flex-1'
          } ${
            isActive
              ? 'tab-active-connected h-[var(--aether-tab-h,32px)] rounded-t-xl text-chrome'
              : 'h-[calc(var(--aether-tab-h,32px)-4px)] mb-[4px] rounded-lg text-chrome-muted hover:bg-chrome-hover hover:text-chrome'
          } ${isSleeping ? 'opacity-65' : ''} ${
            isDragging ? 'opacity-45 scale-[0.98]' : ''
          }`}
          style={
            (groupColorHex || islandColorHex) && !isActive
              ? { borderBottom: `2px solid ${groupColorHex || islandColorHex}` }
              : isInSplit && !isActive
                ? { borderBottom: '2px solid var(--aether-accent)' }
                : undefined
          }
        >
          {dropIndicator === 'before' && (
            <span
              aria-hidden="true"
              className="pointer-events-none absolute left-0 top-1 bottom-1 w-[2px] rounded-full bg-accent z-20"
            />
          )}
          {dropIndicator === 'after' && (
            <span
              aria-hidden="true"
              className="pointer-events-none absolute right-0 top-1 bottom-1 w-[2px] rounded-full bg-accent z-20"
            />
          )}
          {/* Crisp top accent hairline on active tab (container / group / island aware) */}
          {isActive && (
            <span
              className="absolute top-0 left-3 right-3 h-[2px] rounded-b-full"
              style={{ backgroundColor: accentLineColor || 'var(--aether-accent)' }}
            />
          )}

          {/* Favicon / Loader / Hibernation / Suspended dot / Letter fallback */}
          <div className="relative flex items-center justify-center w-4 h-4 shrink-0">
            {renderIcon()}
            {tab.isSuspended && !tab.isHibernated && (
              <span
                title={t('eco.sleeping')}
                className="absolute -bottom-0.5 -right-0.5 w-1.5 h-1.5 rounded-full bg-amber-400 ring-1 ring-[var(--aether-surface)]"
              />
            )}
          </div>

          {/* Title */}
          {!tab.isPinned && (
            <span className="truncate text-[12px] font-medium flex-1 leading-none">
              {title}
            </span>
          )}

          {/* Audio / Mute indicator */}
          {!tab.isPinned && (tab.isAudible || tab.isMuted) && (
            <button
              type="button"
              aria-label={tab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
              title={tab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
              onClick={(e) => {
                e.stopPropagation();
                onToggleMute(tab.id);
              }}
              className="p-0.5 rounded hover:bg-chrome-bg text-chrome-muted hover:text-chrome shrink-0 opacity-100 group-focus-within:opacity-100 focus:opacity-100"
            >
              {tab.isMuted ? (
                <VolumeX className="w-3 h-3 text-[var(--aether-danger-fg)]" />
              ) : (
                <Volume2 className="w-3 h-3 text-[var(--aether-success-fg)]" />
              )}
            </button>
          )}

          {/* Close button */}
          {!tab.isPinned && (
            <button
              type="button"
              aria-label={`${t('tabs.closeTab')}: ${title}`}
              onClick={(e) => {
                e.stopPropagation();
                onClose(tab.id);
              }}
              className={`p-0.5 rounded hover:bg-chrome-bg text-chrome-muted hover:text-chrome shrink-0 ${
                isActive
                  ? 'opacity-80 hover:opacity-100 focus:opacity-100'
                  : 'opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100'
              }`}
            >
              <X className="w-3 h-3" />
            </button>
          )}
        </div>
      );
    }

    // Arc-style square Favorites tile for pinned vertical tabs
    if (favoriteTile) {
      return (
        <div
          role="tab"
          tabIndex={tabIndex}
          aria-selected={isActive}
          aria-label={title}
          data-tab-id={tab.id}
          data-tab-pinned="true"
          onKeyDown={handleKeyDown}
          onPointerDown={handlePointerDown}
          onAuxClick={handleAuxClick}
          onMouseEnter={handleMouseEnter}
          onMouseLeave={handleMouseLeave}
          onContextMenu={(e) => onContextMenu(e, tab.id)}
          className={`relative flex items-center justify-center h-11 rounded-xl cursor-pointer transition-colors border ${
            isActive
              ? 'bg-chrome-elevated border-accent surface-specular'
              : 'bg-chrome-bg/70 border-chrome hover:bg-chrome-hover'
          } ${isSleeping ? 'opacity-65' : ''} ${isDragging ? 'opacity-45 scale-[0.98]' : ''}`}
        >
          {dropIndicator === 'before' && (
            <span
              aria-hidden="true"
              className="pointer-events-none absolute top-0 left-1.5 right-1.5 h-[2px] rounded-full bg-accent z-20"
            />
          )}
          {dropIndicator === 'after' && (
            <span
              aria-hidden="true"
              className="pointer-events-none absolute bottom-0 left-1.5 right-1.5 h-[2px] rounded-full bg-accent z-20"
            />
          )}
          <div className="relative flex items-center justify-center w-5 h-5">
            {renderIcon()}
            {tab.isSuspended && !tab.isHibernated && (
              <span className="absolute -bottom-0.5 -right-0.5 w-1.5 h-1.5 rounded-full bg-amber-400" />
            )}
          </div>
        </div>
      );
    }

    // Vertical variant
    return (
      <div
        role="tab"
        tabIndex={tabIndex}
        aria-selected={isActive}
        aria-label={title}
        data-tab-id={tab.id}
        data-tab-pinned={tab.isPinned ? 'true' : 'false'}
        onKeyDown={handleKeyDown}
        onPointerDown={handlePointerDown}
        onAuxClick={handleAuxClick}
        onMouseEnter={handleMouseEnter}
        onMouseLeave={handleMouseLeave}
        onContextMenu={(e) => onContextMenu(e, tab.id)}
        className={`group relative flex items-center gap-2.5 h-9 rounded-xl px-2.5 cursor-pointer transition-colors overflow-hidden ${
          collapsed ? 'justify-center px-0 w-9 mx-auto' : 'w-full'
        } ${
          isActive
            ? 'bg-chrome-elevated text-chrome surface-specular ring-1 ring-inset ring-[var(--aether-border-strong)]'
            : 'text-chrome-muted hover:bg-chrome-hover hover:text-chrome'
        } ${isSleeping ? 'opacity-65' : ''} ${
          isDragging ? 'opacity-45 scale-[0.98]' : ''
        }`}
        style={
          (groupColorHex || islandColorHex) && !collapsed
            ? { borderLeft: `3px solid ${groupColorHex || islandColorHex}` }
            : isInSplit && !collapsed
              ? { borderLeft: '3px solid var(--aether-accent)' }
              : isActive && !collapsed
                ? { borderLeft: `3px solid ${workspaceColorHex || 'var(--aether-accent)'}` }
                : undefined
        }
      >
        {dropIndicator === 'before' && (
          <span
            aria-hidden="true"
            className="pointer-events-none absolute top-0 left-2 right-2 h-[2px] rounded-full bg-accent z-20"
          />
        )}
        {dropIndicator === 'after' && (
          <span
            aria-hidden="true"
            className="pointer-events-none absolute bottom-0 left-2 right-2 h-[2px] rounded-full bg-accent z-20"
          />
        )}
        <div className="relative flex items-center justify-center w-4 h-4 shrink-0">
          {renderIcon()}
          {tab.isSuspended && !tab.isHibernated && (
            <span className="absolute -bottom-0.5 -right-0.5 w-1.5 h-1.5 rounded-full bg-amber-400" />
          )}
        </div>

        {!collapsed && (
          <>
            <span className="truncate text-[12px] font-medium flex-1">{title}</span>

            {tab.isPinned && <Pin className="w-3 h-3 text-chrome-muted shrink-0" />}

            {(tab.isAudible || tab.isMuted) && (
              <button
                type="button"
                aria-label={tab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
                title={tab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
                onClick={(e) => {
                  e.stopPropagation();
                  onToggleMute(tab.id);
                }}
                className="p-0.5 rounded hover:bg-chrome-bg shrink-0 opacity-100 group-focus-within:opacity-100 focus:opacity-100"
              >
                {tab.isMuted ? (
                  <VolumeX className="w-3 h-3 text-[var(--aether-danger-fg)]" />
                ) : (
                  <Volume2 className="w-3 h-3 text-[var(--aether-success-fg)]" />
                )}
              </button>
            )}

            {!tab.isPinned && (
              <button
                type="button"
                aria-label={`${t('tabs.closeTab')}: ${title}`}
                onClick={(e) => {
                  e.stopPropagation();
                  onClose(tab.id);
                }}
                className="p-0.5 rounded hover:bg-chrome-bg opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 shrink-0"
              >
                <X className="w-3 h-3" />
              </button>
            )}
          </>
        )}
      </div>
    );
  }
);

TabItem.displayName = 'TabItem';
