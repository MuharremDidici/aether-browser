import React, { useEffect, useState, useSyncExternalStore } from 'react';
import {
  Activity,
  Bookmark,
  Clock,
  Download,
  EyeOff,
  KeyRound,
  Loader2,
  Moon,
  Pin,
  Puzzle,
  Settings,
  Users,
  Volume2,
  VolumeX,
  X,
} from 'lucide-react';
import type { Tab } from '@shared/types';
import { getDisplayTabTitle, getHostname, isSafeChromeImageSrc } from '../utils/format';
import { getContrastTextColor } from '../utils/theme';
import { useI18n } from '../i18n';
export { getLocalizedWorkspaceName } from '../utils/workspace';

// Lightweight multi-tab selection store shared between Titlebar, VerticalTabBar, and TabContextMenu
let selectedTabIdsState: string[] = [];
let selectionAnchorId: string | null = null;
const selectionListeners = new Set<() => void>();

function emitSelection(): void {
  for (const listener of selectionListeners) listener();
}

export function subscribeTabSelection(listener: () => void): () => void {
  selectionListeners.add(listener);
  return () => {
    selectionListeners.delete(listener);
  };
}

export function getSelectedTabIds(): string[] {
  return selectedTabIdsState;
}

export function useSelectedTabIds(): string[] {
  return useSyncExternalStore(subscribeTabSelection, getSelectedTabIds, getSelectedTabIds);
}

export function clearTabSelection(): void {
  if (selectedTabIdsState.length === 0 && selectionAnchorId === null) return;
  selectedTabIdsState = [];
  selectionAnchorId = null;
  emitSelection();
}

export function toggleTabSelection(tabId: string, anchorTabId?: string | null): void {
  const next = new Set(selectedTabIdsState);
  if (next.size === 0 && anchorTabId && anchorTabId !== tabId) {
    next.add(anchorTabId);
  }
  if (next.has(tabId)) {
    next.delete(tabId);
  } else {
    next.add(tabId);
  }
  selectionAnchorId = tabId;
  selectedTabIdsState = Array.from(next);
  emitSelection();
}

export function selectTabRange(
  orderedIds: string[],
  targetTabId: string,
  fallbackAnchorId?: string | null
): void {
  const anchor =
    (selectionAnchorId && orderedIds.includes(selectionAnchorId) ? selectionAnchorId : null) ??
    (fallbackAnchorId && orderedIds.includes(fallbackAnchorId) ? fallbackAnchorId : null) ??
    targetTabId;
  const start = orderedIds.indexOf(anchor);
  const end = orderedIds.indexOf(targetTabId);
  if (start === -1 || end === -1) {
    selectedTabIdsState = [targetTabId];
    selectionAnchorId = targetTabId;
    emitSelection();
    return;
  }
  const lo = Math.min(start, end);
  const hi = Math.max(start, end);
  selectedTabIdsState = orderedIds.slice(lo, hi + 1);
  if (!selectionAnchorId) selectionAnchorId = anchor;
  emitSelection();
}

export function pruneTabSelection(validIds: ReadonlySet<string>): void {
  if (selectedTabIdsState.length === 0) return;
  const filtered = selectedTabIdsState.filter((id) => validIds.has(id));
  if (filtered.length !== selectedTabIdsState.length) {
    selectedTabIdsState = filtered;
    if (selectionAnchorId && !validIds.has(selectionAnchorId)) {
      selectionAnchorId = filtered[0] ?? null;
    }
    emitSelection();
  }
}

interface TabItemProps {
  tab: Tab;
  isActive: boolean;
  isSelected?: boolean;
  isInSplit: boolean;
  variant: 'horizontal' | 'vertical';
  capsule?: boolean;
  tabIndex?: number;
  collapsed?: boolean;
  favoriteTile?: boolean;
  reducedMotion?: boolean;
  groupColorHex?: string;
  islandColorHex?: string;
  workspaceColorHex?: string;
  unifiedMode?: boolean;
  onActivate: (tabId: string) => void;
  onMultiSelect?: (e: React.PointerEvent<HTMLDivElement>, tab: Tab) => void;
  onClose: (tabId: string) => void;
  onToggleMute: (tabId: string) => void;
  onContextMenu: (e: React.MouseEvent, tabId: string) => void;
  onPointerDownTab?: (e: React.PointerEvent<HTMLDivElement>, tab: Tab) => void;
  isDragging?: boolean;
  isDetaching?: boolean;
  dragStyle?: React.CSSProperties;
  dropIndicator?: 'before' | 'after' | null;
  onHoverStart?: (tab: Tab, rect: DOMRect) => void;
  onHoverEnd?: (tabId: string) => void;
}

const FALLBACK_PALETTE = [
  '#2563eb',
  '#10b981',
  '#06b6d4',
  '#8b5cf6',
  '#f59e0b',
  '#ec4899',
  '#14b8a6',
  '#f97316',
];

export const AetherPageMark: React.FC<{ className?: string }> = ({
  className = 'w-3.5 h-3.5 text-accent',
}) => (
  <svg
    aria-hidden="true"
    viewBox="0 0 16 16"
    fill="none"
    className={className}
  >
    <path
      d="M8 2L2.75 13.5H5.2L6.45 10.6H9.55L10.8 13.5H13.25L8 2Z"
      stroke="currentColor"
      strokeWidth="1.4"
      strokeLinejoin="round"
    />
    <path d="M5.6 9.1H10.4" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" />
  </svg>
);

export function renderInternalPageIcon(
  url: string,
  className = 'w-3.5 h-3.5 text-accent'
): React.ReactNode {
  const host = url.replace(/^aether:\/\//i, '').split(/[/?#]/)[0]?.toLowerCase() ?? '';
  switch (host) {
    case 'settings':
      return <Settings className={className} />;
    case 'vault':
      return <KeyRound className={className} />;
    case 'downloads':
      return <Download className={className} />;
    case 'history':
      return <Clock className={className} />;
    case 'bookmarks':
      return <Bookmark className={className} />;
    case 'extensions':
      return <Puzzle className={className} />;
    case 'performance':
      return <Activity className={className} />;
    case 'profiles':
      return <Users className={className} />;
    default:
      return <AetherPageMark className={className} />;
  }
}

function getDeterministicBadge(url: string, title: string): { letter: string; color: string } {
  const host = getHostname(url).replace(/^www\./i, '');
  const seed = host || title || 'A';
  let hash = 0;
  for (let i = 0; i < seed.length; i++) {
    hash = (hash * 31 + seed.charCodeAt(i)) | 0;
  }
  const color = FALLBACK_PALETTE[Math.abs(hash) % FALLBACK_PALETTE.length] ?? '#2563eb';
  const letter = (seed.charAt(0) || 'A').toUpperCase();
  return { letter, color };
}

export const TabItem: React.FC<TabItemProps> = React.memo(
  ({
    tab,
    isActive,
    isSelected = false,
    isInSplit,
    variant,
    capsule = false,
    tabIndex = 0,
    collapsed = false,
    favoriteTile = false,
    reducedMotion = false,
    groupColorHex,
    islandColorHex,
    workspaceColorHex,
    unifiedMode = false,
    onActivate,
    onMultiSelect,
    onClose,
    onToggleMute,
    onContextMenu,
    onPointerDownTab,
    isDragging = false,
    isDetaching = false,
    dragStyle,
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

    const title = getDisplayTabTitle(tab, t);
    const isSleeping = Boolean(tab.isHibernated || tab.isSuspended);
    const sleepTooltip = tab.isHibernated
      ? t('tabs.hibernated')
      : tab.isSuspended
        ? t('eco.sleeping')
        : undefined;
    const accentLineColor = groupColorHex || islandColorHex || workspaceColorHex;

    const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
      if (e.button === 1 && !tab.isPinned) {
        e.preventDefault();
        return;
      }
      if (e.button !== 0) return;
      const target = e.target as HTMLElement | null;
      if (target?.closest('.tab-action-btn')) return;
      if ((e.ctrlKey || e.metaKey || e.shiftKey) && onMultiSelect) {
        e.preventDefault();
        onMultiSelect(e, tab);
        return;
      }
      if (selectedTabIdsState.length > 0) {
        clearTabSelection();
      }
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

    const handleTriggerKeyDown = (e: React.KeyboardEvent<HTMLButtonElement>) => {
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
        return renderInternalPageIcon(tab.url, 'w-3.5 h-3.5 text-accent');
      }
      if (isSafeChromeImageSrc(tab.favicon) && !faviconFailed) {
        return (
          <img
            src={tab.favicon}
            alt=""
            draggable={false}
            className={`w-3.5 h-3.5 rounded-sm object-contain ${tab.isSuspended ? 'opacity-55' : ''}`}
            loading="lazy"
            onError={() => setFaviconFailed(true)}
          />
        );
      }
      const badge = getDeterministicBadge(tab.url, title);
      return (
        <span
          className="flex items-center justify-center w-4 h-4 rounded-[4px] text-[11px] font-bold leading-none"
          style={{ backgroundColor: badge.color, color: getContrastTextColor(badge.color) }}
        >
          {badge.letter}
        </span>
      );
    };

    const renderStatusIconSlot = (sizeClass = 'w-4 h-4') => (
      <div
        title={sleepTooltip}
        className={`relative flex items-center justify-center ${sizeClass} shrink-0 ${
          tab.isSuspended && !tab.isHibernated
            ? 'rounded-full ring-1 ring-dashed ring-chrome-muted/45'
            : ''
        }`}
      >
        {renderIcon()}
        {tab.isSuspended && !tab.isHibernated && (
          <Moon
            aria-hidden="true"
            className="absolute -bottom-0.5 -right-0.5 w-2.5 h-2.5 text-chrome-muted bg-chrome-surface rounded-full p-[0.5px]"
          />
        )}
      </div>
    );

    const renderCornerAudioBadge = (posClass: string) => {
      if (!tab.isAudible && !tab.isMuted) return null;
      return (
        <button
          type="button"
          aria-label={tab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
          title={tab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
          onPointerDown={(e) => e.stopPropagation()}
          onMouseDown={(e) => e.stopPropagation()}
          onClick={(e) => {
            e.stopPropagation();
            onToggleMute(tab.id);
          }}
          className={`tab-action-btn absolute ${posClass} w-6 h-6 min-w-[24px] min-h-[24px] flex items-center justify-center z-10 rounded-full focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent)]`}
        >
          <span className="w-4 h-4 rounded-full bg-chrome-surface border border-chrome flex items-center justify-center shadow-sm hover:border-accent">
            {tab.isMuted ? (
              <VolumeX className="w-2.5 h-2.5 text-[var(--aether-danger-fg)]" />
            ) : (
              <Volume2 className="w-2.5 h-2.5 text-[var(--aether-success-fg)]" />
            )}
          </span>
        </button>
      );
    };

    if (variant === 'horizontal') {
      return (
        <div
          data-selected={isSelected ? 'true' : undefined}
          data-tab-id={tab.id}
          data-tab-pinned={tab.isPinned ? 'true' : 'false'}
          data-tab-private={tab.isPrivate ? 'true' : undefined}
          onPointerDown={handlePointerDown}
          onAuxClick={handleAuxClick}
          onMouseEnter={handleMouseEnter}
          onMouseLeave={handleMouseLeave}
          onContextMenu={(e) => onContextMenu(e, tab.id)}
          className={`app-no-drag group relative flex items-center gap-1 cursor-pointer transition-colors shrink-0 overflow-hidden ${
            tab.isPinned
              ? capsule
                ? 'w-8 justify-center px-0'
                : 'w-9 justify-center px-0'
              : capsule
                ? 'px-1.5 min-w-[76px] max-w-[184px] flex-1'
                : 'px-2.5 min-w-[108px] max-w-[232px] flex-1'
          } ${
            capsule
              ? isActive
                ? `aether-tab-capsule h-[calc(var(--aether-tab-h,34px)-2px)] rounded-[10px] text-chrome ${
                    tab.isPrivate
                      ? 'border border-[var(--aether-private-border)] bg-[var(--aether-private-bg-active)]'
                      : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]'
                  }`
                : `h-[calc(var(--aether-tab-h,34px)-4px)] rounded-[10px] ${
                    isSelected
                      ? 'bg-accent-soft/40 ring-1 ring-inset ring-accent/70 text-chrome'
                      : tab.isPrivate
                        ? 'border border-[var(--aether-private-border)] bg-[var(--aether-private-bg)] text-[var(--aether-private-fg)] hover:bg-[var(--aether-private-bg-hover)]'
                        : 'text-chrome-secondary hover:bg-[var(--aether-tonal-surface-high)] hover:text-chrome'
                  }`
              : isActive
                ? `tab-active-connected h-[var(--aether-tab-h,34px)] rounded-t-[10px] text-chrome ${
                    tab.isPrivate
                      ? 'border border-[var(--aether-private-border)] bg-[var(--aether-private-bg-active)]'
                      : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))]'
                  }`
                : `h-[calc(var(--aether-tab-h,34px)-5px)] mb-[3px] rounded-[10px] ${
                    isSelected
                      ? 'bg-accent-soft/40 ring-1 ring-inset ring-accent/70 text-chrome'
                      : tab.isPrivate
                        ? 'border border-[var(--aether-private-border)] bg-[var(--aether-private-bg)] text-[var(--aether-private-fg)] hover:bg-[var(--aether-private-bg-hover)]'
                        : 'text-chrome-secondary hover:bg-[var(--aether-tonal-surface-high)] hover:text-chrome'
                  }`
          } ${isSleeping && !isDragging ? 'opacity-65' : ''} ${
            isDragging && !isDetaching
              ? 'z-30 shadow-lg ring-1 ring-accent/50 bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome opacity-100'
              : ''
          }`}
          style={dragStyle}
        >
          {!isActive && (groupColorHex || islandColorHex || isInSplit || (unifiedMode && workspaceColorHex)) && (
            <span
              aria-hidden="true"
              data-tab-container-underline={unifiedMode && workspaceColorHex ? 'true' : undefined}
              className="pointer-events-none absolute left-2 right-2 bottom-0 h-[2px] rounded-full"
              style={{
                backgroundColor:
                  unifiedMode && workspaceColorHex && !isInSplit
                    ? workspaceColorHex
                    : groupColorHex || islandColorHex || 'var(--aether-accent)',
              }}
            />
          )}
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
              className="pointer-events-none absolute top-0 left-3 right-3 h-[2px] rounded-b-full"
              style={{
                backgroundColor: tab.isPrivate
                  ? 'var(--aether-private-accent)'
                  : accentLineColor || 'var(--aether-accent)',
              }}
            />
          )}

          <button
            type="button"
            role="tab"
            tabIndex={tabIndex}
            aria-selected={isActive}
            aria-label={title}
            onKeyDown={handleTriggerKeyDown}
            onClick={() => {
              if (!isActive) onActivate(tab.id);
            }}
            className={`flex items-center gap-1.5 min-w-0 h-full text-left cursor-pointer select-none rounded-md focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent ${
              tab.isPinned ? 'w-full justify-center' : 'flex-1'
            }`}
          >
            {/* Favicon / Loader / Hibernation / Suspended dot / Letter fallback */}
            {renderStatusIconSlot('w-4 h-4')}

            {!tab.isPinned && (
              <>
                {tab.isPrivate && (
                  <span
                    title={t('private.badge')}
                    className="inline-flex items-center shrink-0 text-[var(--aether-private-fg)]"
                  >
                    <EyeOff className="w-3 h-3" />
                  </span>
                )}
                <span
                  className={`truncate min-w-0 text-[12px] flex-1 leading-[1.35] py-[1px] ${
                    isActive ? 'font-semibold text-chrome' : 'font-medium'
                  }`}
                >
                  {title}
                </span>
              </>
            )}
          </button>

          {tab.isPinned && tab.isPrivate && (
            <span
              title={t('private.badge')}
              className="pointer-events-none absolute top-0.5 right-0.5 text-[var(--aether-private-fg)]"
            >
              <EyeOff className="w-2.5 h-2.5" />
            </span>
          )}

          {tab.isPinned && renderCornerAudioBadge('-bottom-0.5 -right-0.5')}

          {/* Non-overlapping inline action slot for Mute & Close */}
          {!tab.isPinned && (
            <div className="flex items-center gap-0.5 shrink-0">
              {(tab.isAudible || tab.isMuted) && (
                <button
                  type="button"
                  aria-label={tab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
                  title={tab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
                  onPointerDown={(e) => e.stopPropagation()}
                  onMouseDown={(e) => e.stopPropagation()}
                  onClick={(e) => {
                    e.stopPropagation();
                    onToggleMute(tab.id);
                  }}
                  className="tab-action-btn w-[18px] h-[18px] flex items-center justify-center rounded-full hover:bg-[var(--aether-tonal-surface-high)] text-chrome-muted hover:text-chrome shrink-0"
                >
                  {tab.isMuted ? (
                    <VolumeX className="w-3 h-3 text-[var(--aether-danger-fg)]" />
                  ) : (
                    <Volume2 className="w-3 h-3 text-[var(--aether-success-fg)]" />
                  )}
                </button>
              )}

              <button
                type="button"
                tabIndex={isActive ? 0 : -1}
                aria-label={`${t('tabs.closeTab')}: ${title}`}
                onPointerDown={(e) => e.stopPropagation()}
                onMouseDown={(e) => e.stopPropagation()}
                onClick={(e) => {
                  e.stopPropagation();
                  onClose(tab.id);
                }}
                className={`tab-action-btn w-6 h-6 min-w-[24px] min-h-[24px] flex items-center justify-center rounded-full text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] shrink-0 transition-opacity focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent)] ${
                  isActive
                    ? 'opacity-80 hover:opacity-100 focus-visible:opacity-100'
                    : 'opacity-0 pointer-events-none group-hover:opacity-100 group-hover:pointer-events-auto group-focus-within:opacity-100 group-focus-within:pointer-events-auto focus-visible:opacity-100 focus-visible:pointer-events-auto'
                }`}
              >
                <X className="w-3 h-3" />
              </button>
            </div>
          )}
        </div>
      );
    }

    // Arc-style square Favorites tile for pinned vertical tabs
    if (favoriteTile) {
      return (
        <div
          data-selected={isSelected ? 'true' : undefined}
          data-tab-id={tab.id}
          data-tab-pinned="true"
          data-tab-private={tab.isPrivate ? 'true' : undefined}
          onPointerDown={handlePointerDown}
          onAuxClick={handleAuxClick}
          onMouseEnter={handleMouseEnter}
          onMouseLeave={handleMouseLeave}
          onContextMenu={(e) => onContextMenu(e, tab.id)}
          className={`relative flex items-center justify-center h-11 rounded-xl cursor-pointer transition-colors ${
            tab.isPrivate
              ? isActive
                ? 'border bg-[var(--aether-private-bg-active)] border-[var(--aether-private-border)] surface-specular'
                : isSelected
                  ? 'border bg-accent-soft/40 border-accent/70'
                  : 'border bg-[var(--aether-private-bg)] border-[var(--aether-private-border)] text-[var(--aether-private-fg)] hover:bg-[var(--aether-private-bg-hover)]'
              : isActive
                ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] ring-1 ring-[var(--aether-tonal-indigo)]/25 surface-specular'
                : isSelected
                  ? 'bg-accent-soft/40 ring-1 ring-accent/70'
                  : 'bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface-high)]'
          } ${isSleeping && !isDragging ? 'opacity-65' : ''} ${
            isDragging && !isDetaching ? 'z-30 shadow-lg ring-1 ring-accent/50 opacity-100' : ''
          }`}
          style={dragStyle}
        >
          {dropIndicator === 'before' && (
            <span
              aria-hidden="true"
              className="pointer-events-none absolute left-0 top-1.5 bottom-1.5 w-[2px] rounded-full bg-accent z-20"
            />
          )}
          {dropIndicator === 'after' && (
            <span
              aria-hidden="true"
              className="pointer-events-none absolute right-0 top-1.5 bottom-1.5 w-[2px] rounded-full bg-accent z-20"
            />
          )}
          <button
            type="button"
            role="tab"
            tabIndex={tabIndex}
            aria-selected={isActive}
            aria-label={title}
            onKeyDown={handleTriggerKeyDown}
            onClick={() => {
              if (!isActive) onActivate(tab.id);
            }}
            className="w-full h-full flex items-center justify-center rounded-xl cursor-pointer select-none focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent"
          >
            {renderStatusIconSlot('w-5 h-5')}
          </button>
          {tab.isPrivate && (
            <span
              title={t('private.badge')}
              className="pointer-events-none absolute top-1 left-1 text-[var(--aether-private-fg)]"
            >
              <EyeOff className="w-2.5 h-2.5" />
            </span>
          )}
          {renderCornerAudioBadge('bottom-0.5 right-0.5')}
        </div>
      );
    }

    // Vertical variant
    return (
      <div
        data-selected={isSelected ? 'true' : undefined}
        data-tab-id={tab.id}
        data-tab-pinned={tab.isPinned ? 'true' : 'false'}
        data-tab-private={tab.isPrivate ? 'true' : undefined}
        onPointerDown={handlePointerDown}
        onAuxClick={handleAuxClick}
        onMouseEnter={handleMouseEnter}
        onMouseLeave={handleMouseLeave}
        onContextMenu={(e) => onContextMenu(e, tab.id)}
        className={`group relative flex items-center gap-1.5 h-9 rounded-[10px] cursor-pointer transition-colors overflow-hidden ${
          collapsed ? 'justify-center px-0 w-9 mx-auto' : 'w-full pl-3 pr-2'
        } ${
          tab.isPrivate
            ? isActive
              ? 'bg-[var(--aether-private-bg-active)] text-chrome surface-specular border border-[var(--aether-private-border)]'
              : isSelected
                ? 'bg-accent-soft/40 text-chrome ring-1 ring-inset ring-accent/70'
                : 'bg-[var(--aether-private-bg)] border border-[var(--aether-private-border)] text-[var(--aether-private-fg)] hover:bg-[var(--aether-private-bg-hover)]'
            : isActive
              ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome surface-specular shadow-[var(--aether-shadow-rest)]'
              : isSelected
                ? 'bg-accent-soft/40 text-chrome ring-1 ring-inset ring-accent/70'
                : 'text-chrome-muted hover:bg-[var(--aether-tonal-surface-high)] hover:text-chrome'
        } ${isSleeping && !isDragging ? 'opacity-65' : ''} ${
          isDragging && !isDetaching ? 'z-30 shadow-lg ring-1 ring-accent/50 bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome opacity-100' : ''
        }`}
        style={dragStyle}
      >
        {!collapsed && (groupColorHex || islandColorHex || isInSplit || isActive || (unifiedMode && workspaceColorHex)) && (
          <span
            aria-hidden="true"
            data-tab-container-rail={unifiedMode && workspaceColorHex ? 'true' : undefined}
            className="pointer-events-none absolute left-1 top-2 bottom-2 w-[3px] rounded-full z-10"
            style={{
              backgroundColor:
                unifiedMode && workspaceColorHex && !isInSplit && !tab.isPrivate
                  ? workspaceColorHex
                  : groupColorHex ||
                    islandColorHex ||
                    (isInSplit
                      ? 'var(--aether-accent)'
                      : tab.isPrivate
                        ? 'var(--aether-private-accent)'
                        : workspaceColorHex || 'var(--aether-accent)'),
            }}
          />
        )}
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

        <button
          type="button"
          role="tab"
          tabIndex={tabIndex}
          aria-selected={isActive}
          aria-label={title}
          onKeyDown={handleTriggerKeyDown}
          onClick={() => {
            if (!isActive) onActivate(tab.id);
          }}
          className={`flex items-center gap-2.5 min-w-0 h-full text-left cursor-pointer select-none rounded-lg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent ${
            collapsed ? 'w-full justify-center' : 'flex-1'
          }`}
        >
          {renderStatusIconSlot('w-4 h-4')}

          {!collapsed && (
            <>
              <span className="truncate min-w-0 text-[12px] font-medium flex-1 leading-[1.35] py-[1px]">
                {title}
              </span>

              {tab.isPrivate && (
                <span
                  title={t('private.badge')}
                  className="inline-flex items-center shrink-0 text-[var(--aether-private-fg)]"
                >
                  <EyeOff className="w-3 h-3" />
                </span>
              )}

              {tab.isPinned && <Pin className="w-3 h-3 text-chrome-muted shrink-0" />}
            </>
          )}
        </button>

        {collapsed && tab.isPrivate && (
          <span
            title={t('private.badge')}
            className="pointer-events-none absolute top-0.5 right-0.5 text-[var(--aether-private-fg)]"
          >
            <EyeOff className="w-2.5 h-2.5" />
          </span>
        )}

        {collapsed && renderCornerAudioBadge('bottom-0.5 right-0.5')}

        {!collapsed && (
          <div className="flex items-center gap-0.5 shrink-0">
            {(tab.isAudible || tab.isMuted) && (
              <button
                type="button"
                aria-label={tab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
                title={tab.isMuted ? t('tabs.unmuteTab') : t('tabs.muteTab')}
                onPointerDown={(e) => e.stopPropagation()}
                onMouseDown={(e) => e.stopPropagation()}
                onClick={(e) => {
                  e.stopPropagation();
                  onToggleMute(tab.id);
                }}
                className="tab-action-btn w-5 h-5 flex items-center justify-center rounded-full hover:bg-[var(--aether-tonal-surface-high)] shrink-0"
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
                tabIndex={isActive ? 0 : -1}
                aria-label={`${t('tabs.closeTab')}: ${title}`}
                onPointerDown={(e) => e.stopPropagation()}
                onMouseDown={(e) => e.stopPropagation()}
                onClick={(e) => {
                  e.stopPropagation();
                  onClose(tab.id);
                }}
                className="tab-action-btn w-6 h-6 min-w-[24px] min-h-[24px] flex items-center justify-center rounded-full opacity-0 pointer-events-none group-hover:opacity-100 group-hover:pointer-events-auto group-focus-within:opacity-100 group-focus-within:pointer-events-auto focus-visible:opacity-100 focus-visible:pointer-events-auto hover:bg-[var(--aether-tonal-surface-high)] text-chrome-muted hover:text-chrome transition-opacity shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent)]"
              >
                <X className="w-3 h-3" />
              </button>
            )}
          </div>
        )}
      </div>
    );
  }
);

TabItem.displayName = 'TabItem';
