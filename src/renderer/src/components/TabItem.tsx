import React, { useSyncExternalStore } from 'react';
import {
  Columns2,
  EyeOff,
  Moon,
  Pin,
  Volume2,
  VolumeX,
  X,
} from 'lucide-react';
import type { Tab } from '@shared/types';
import { getDisplayTabTitle } from '../utils/format';
import { useI18n } from '../i18n';
import {
  AetherPageMark,
  renderInternalPageIcon,
  SiteFavicon,
  type SiteFaviconSize,
} from './chrome/SiteFavicon';
export { getLocalizedWorkspaceName } from '../utils/workspace';
export { AetherPageMark, renderInternalPageIcon };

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
  inGroupContainer?: boolean;
  onActivate: (tabId: string) => void;
  onMultiSelect?: (e: React.PointerEvent<HTMLDivElement>, tab: Tab) => void;
  onClose: (tabId: string) => void;
  onToggleMute: (tabId: string) => void;
  onSplitWithTab?: (tabId: string) => void;
  onContextMenu: (e: React.MouseEvent, tabId: string) => void;
  onPointerDownTab?: (e: React.PointerEvent<HTMLDivElement>, tab: Tab) => void;
  isDragging?: boolean;
  isDetaching?: boolean;
  dragStyle?: React.CSSProperties;
  dropIndicator?: 'before' | 'after' | null;
  onHoverStart?: (tab: Tab, rect: DOMRect) => void;
  onHoverEnd?: (tabId: string) => void;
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
    inGroupContainer = false,
    onActivate,
    onMultiSelect,
    onClose,
    onToggleMute,
    onSplitWithTab,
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

    const renderStatusIconSlot = (size: SiteFaviconSize = 'sm', framed = false) => (
      <div
        title={sleepTooltip}
        className={`relative inline-flex items-center justify-center shrink-0 ${
          !framed
            ? size === 'lg'
              ? 'w-5 h-5'
              : 'w-4 h-4'
            : ''
        } ${
          !framed && tab.isSuspended && !tab.isHibernated
            ? 'rounded-ae-sm ring-1 ring-dashed ring-chrome-muted/45'
            : ''
        }`}
      >
        <SiteFavicon
          src={tab.favicon}
          url={tab.url}
          title={title}
          size={size}
          framed={framed}
          isLoading={tab.isLoading}
          isHibernated={tab.isHibernated}
          isSuspended={tab.isSuspended}
          reducedMotion={reducedMotion}
        />
        {!framed && tab.isSuspended && !tab.isHibernated && (
          <Moon
            aria-hidden="true"
            strokeWidth={1.75}
            className="absolute -bottom-0.5 -end-0.5 w-2.5 h-2.5 text-chrome-muted bg-chrome-surface rounded-full p-[0.5px]"
          />
        )}
      </div>
    );

    const renderCornerAudioBadge = (
      posClass: string,
      badgeRingClass = 'ring-chrome-surface'
    ) => {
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
          <span
            className={`w-[15px] h-[15px] rounded-full bg-tonal-tile border border-chrome ring-2 ${badgeRingClass} flex items-center justify-center shadow-ae-rest hover:border-accent`}
          >
            {tab.isMuted ? (
              <VolumeX strokeWidth={1.75} className="w-2.5 h-2.5 text-[var(--aether-danger-fg)]" />
            ) : (
              <Volume2 strokeWidth={1.75} className="w-2.5 h-2.5 text-[var(--aether-success-fg)]" />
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
                ? `aether-tab-capsule h-[calc(var(--aether-tab-h,34px)-2px)] rounded-ae-md text-chrome ${
                    tab.isPrivate
                      ? 'border border-[var(--aether-private-border)] bg-[var(--aether-private-bg-active)]'
                      : 'bg-tonal-tile shadow-ae-rest'
                  }`
                : `h-[calc(var(--aether-tab-h,34px)-4px)] rounded-ae-md ${
                    isSelected
                      ? 'bg-accent-soft/40 ring-1 ring-inset ring-accent/70 text-chrome'
                      : tab.isPrivate
                        ? 'border border-[var(--aether-private-border)] bg-[var(--aether-private-bg)] text-[var(--aether-private-fg)] hover:bg-[var(--aether-private-bg-hover)]'
                        : 'text-chrome-secondary hover:bg-[var(--aether-tonal-surface-high)] hover:text-chrome'
                  }`
              : isActive
                ? `tab-active-connected h-[var(--aether-tab-h,34px)] rounded-t-ae-lg text-chrome ${
                    tab.isPrivate
                      ? 'border border-[var(--aether-private-border)] bg-[var(--aether-private-bg-active)]'
                      : 'bg-tonal-tile'
                  }`
                : `h-[calc(var(--aether-tab-h,34px)-5px)] mb-[3px] rounded-ae-md ${
                    isSelected
                      ? 'bg-accent-soft/40 ring-1 ring-inset ring-accent/70 text-chrome'
                      : tab.isPrivate
                        ? 'border border-[var(--aether-private-border)] bg-[var(--aether-private-bg)] text-[var(--aether-private-fg)] hover:bg-[var(--aether-private-bg-hover)]'
                        : 'text-chrome-secondary hover:bg-[var(--aether-tonal-surface-high)] hover:text-chrome'
                  }`
          } ${isSleeping && !isDragging ? 'opacity-65' : ''} ${
            isDragging && !isDetaching
              ? 'z-30 shadow-ae-raised ring-1 ring-accent/50 bg-tonal-tile text-chrome opacity-100'
              : ''
          }`}
          style={dragStyle}
        >
          {!isActive && (groupColorHex || islandColorHex || isInSplit || (unifiedMode && workspaceColorHex)) && (
            <span
              aria-hidden="true"
              data-tab-container-underline={unifiedMode && workspaceColorHex ? 'true' : undefined}
              className="pointer-events-none absolute start-2 end-2 bottom-0 h-[2px] rounded-full"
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
              className="pointer-events-none absolute start-0 top-1 bottom-1 w-[2px] rounded-full bg-accent z-20"
            />
          )}
          {dropIndicator === 'after' && (
            <span
              aria-hidden="true"
              className="pointer-events-none absolute end-0 top-1 bottom-1 w-[2px] rounded-full bg-accent z-20"
            />
          )}
          {/* Crisp top accent hairline on active tab (container / group / island aware) */}
          {isActive && (
            <span
              className="pointer-events-none absolute top-0 start-3 end-3 h-[2px] rounded-b-full"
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
            className={`flex items-center gap-1.5 min-w-0 h-full text-start cursor-pointer select-none rounded-ae-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent ${
              tab.isPinned ? 'w-full justify-center' : 'flex-1'
            }`}
          >
            {/* Favicon / Loader / Hibernation / Suspended dot / Letter fallback */}
            {renderStatusIconSlot('sm', false)}

            {!tab.isPinned && (
              <>
                {tab.isPrivate && (
                  <span
                    title={t('private.badge')}
                    className="inline-flex items-center shrink-0 text-[var(--aether-private-fg)]"
                  >
                    <EyeOff strokeWidth={1.75} className="w-3 h-3" />
                  </span>
                )}
                <span
                  className={`truncate min-w-0 text-caption flex-1 leading-[1.35] py-[1px] ${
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
              className="pointer-events-none absolute top-0.5 end-0.5 text-[var(--aether-private-fg)]"
            >
              <EyeOff strokeWidth={1.75} className="w-2.5 h-2.5" />
            </span>
          )}

          {tab.isPinned && renderCornerAudioBadge('-bottom-0.5 -end-0.5')}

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
                    <VolumeX strokeWidth={1.75} className="w-3 h-3 text-[var(--aether-danger-fg)]" />
                  ) : (
                    <Volume2 strokeWidth={1.75} className="w-3 h-3 text-[var(--aether-success-fg)]" />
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
                <X strokeWidth={1.75} className="w-3 h-3" />
              </button>
            </div>
          )}
        </div>
      );
    }

    // Arc-style square Favorites / Essentials tile for pinned vertical tabs
    if (favoriteTile) {
      return (
        <div
          data-selected={isSelected ? 'true' : undefined}
          data-tab-id={tab.id}
          data-tab-pinned="true"
          data-tab-private={tab.isPrivate ? 'true' : undefined}
          data-tab-group-id={tab.groupId || undefined}
          onPointerDown={handlePointerDown}
          onAuxClick={handleAuxClick}
          onMouseEnter={handleMouseEnter}
          onMouseLeave={handleMouseLeave}
          onContextMenu={(e) => onContextMenu(e, tab.id)}
          className={`relative flex items-center justify-center h-11 rounded-ae-lg border cursor-pointer transition-colors duration-ae-micro ease-ae-out ${
            tab.isPrivate
              ? isActive
                ? 'bg-[var(--aether-private-bg-active)] border-[var(--aether-private-border)] surface-specular shadow-ae-rest'
                : isSelected
                  ? 'bg-accent-soft/40 border-accent/70 ring-1 ring-inset ring-accent/40'
                  : 'bg-[var(--aether-private-bg)] border-[var(--aether-private-border)] text-[var(--aether-private-fg)] hover:bg-[var(--aether-private-bg-hover)]'
              : isActive
                ? 'bg-tonal-tile border-[var(--aether-border-strong)] shadow-ae-rest ring-1 ring-inset ring-accent/25 surface-specular'
                : isSelected
                  ? 'bg-accent-soft/40 border-accent/70 ring-1 ring-inset ring-accent/40'
                  : 'bg-[var(--aether-tonal-surface-low)] border-[var(--aether-border)] hover:bg-[var(--aether-tonal-surface-high)] hover:border-[var(--aether-border-strong)]'
          } ${isSleeping && !isDragging ? 'opacity-65' : ''} ${
            isDragging && !isDetaching ? 'z-30 shadow-ae-raised ring-1 ring-accent/50 opacity-100' : ''
          }`}
          style={dragStyle}
        >
          {dropIndicator === 'before' && (
            <span
              aria-hidden="true"
              className="pointer-events-none absolute start-0 top-1.5 bottom-1.5 w-[2px] rounded-full bg-accent z-20"
            />
          )}
          {dropIndicator === 'after' && (
            <span
              aria-hidden="true"
              className="pointer-events-none absolute end-0 top-1.5 bottom-1.5 w-[2px] rounded-full bg-accent z-20"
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
            className="w-full h-full flex items-center justify-center rounded-ae-lg cursor-pointer select-none focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent"
          >
            {renderStatusIconSlot('lg', true)}
          </button>
          {tab.isPrivate && (
            <span
              title={t('private.badge')}
              className="pointer-events-none absolute top-1 start-1 text-[var(--aether-private-fg)]"
            >
              <EyeOff strokeWidth={1.75} className="w-2.5 h-2.5" />
            </span>
          )}
          {renderCornerAudioBadge(
            '-bottom-1.5 -end-1.5',
            isActive
              ? tab.isPrivate
                ? 'ring-[var(--aether-private-bg-active)]'
                : 'ring-[var(--aether-tonal-tile)]'
              : tab.isPrivate
                ? 'ring-[var(--aether-private-bg)]'
                : 'ring-[var(--aether-tonal-surface-low)]'
          )}
        </div>
      );
    }

    // Vertical variant
    const showGroupRail = Boolean(groupColorHex) && !inGroupContainer;
    const hasAccentPip = inGroupContainer
      ? Boolean(isInSplit || (isActive && collapsed))
      : Boolean(
          showGroupRail ||
            islandColorHex ||
            isInSplit ||
            isActive ||
            (unifiedMode && workspaceColorHex)
        );
    const accentPipColor =
      unifiedMode && workspaceColorHex && !isInSplit && !tab.isPrivate && !inGroupContainer
        ? workspaceColorHex
        : (showGroupRail ? groupColorHex : undefined) ||
          islandColorHex ||
          (isInSplit
            ? 'var(--aether-accent)'
            : tab.isPrivate
              ? 'var(--aether-private-accent)'
              : groupColorHex || workspaceColorHex || 'var(--aether-accent)');
    const hasAudio = Boolean(tab.isAudible || tab.isMuted);
    const showCloseAction = !tab.isPinned;
    const showSplitAction = Boolean(
      onSplitWithTab && !isActive && !isInSplit && !collapsed && !tab.isPinned
    );
    const showActiveCloseAtRest = isActive && showCloseAction;
    const verticalTitlePadClass = !collapsed
      ? showActiveCloseAtRest
        ? hasAudio
          ? 'pe-[50px]'
          : 'pe-7'
        : hasAudio
          ? showCloseAction
            ? 'pe-[50px]'
            : 'pe-7'
          : 'pe-1'
      : '';
    const verticalRowStateClass = tab.isPrivate
      ? isActive
        ? 'aether-tab-row-private aether-tab-row-active bg-[var(--aether-private-bg-active)] text-chrome surface-specular border-[var(--aether-private-border)] shadow-ae-rest'
        : isSelected
          ? 'aether-tab-row-private aether-tab-row-selected bg-accent-soft/40 text-chrome border-transparent ring-1 ring-inset ring-accent/70'
          : 'aether-tab-row-private aether-tab-row-inactive bg-[var(--aether-private-bg)] border-[var(--aether-private-border)] text-[var(--aether-private-fg)] hover:bg-[var(--aether-private-bg-hover)]'
      : isActive
        ? 'aether-tab-row-active bg-tonal-tile text-chrome surface-specular border-chrome shadow-ae-rest'
        : isSelected
          ? 'aether-tab-row-selected bg-accent-soft/40 text-chrome border-transparent ring-1 ring-inset ring-accent/70'
          : inGroupContainer
            ? 'aether-tab-row-inactive aether-tab-row-in-group border-transparent text-chrome-secondary hover:text-chrome'
            : 'aether-tab-row-inactive border-transparent text-chrome-secondary hover:bg-[var(--aether-tonal-surface-high)] hover:text-chrome';

    return (
      <div
        data-selected={isSelected ? 'true' : undefined}
        data-tab-id={tab.id}
        data-tab-pinned={tab.isPinned ? 'true' : 'false'}
        data-tab-private={tab.isPrivate ? 'true' : undefined}
        data-tab-group-id={tab.groupId || undefined}
        onPointerDown={handlePointerDown}
        onAuxClick={handleAuxClick}
        onMouseEnter={handleMouseEnter}
        onMouseLeave={handleMouseLeave}
        onContextMenu={(e) => onContextMenu(e, tab.id)}
        className={`group relative flex items-center h-9 rounded-ae-lg border cursor-pointer transition-colors duration-ae-micro ease-ae-out ${
          collapsed ? 'justify-center px-0 w-9 mx-auto' : 'w-full ps-3 pe-1.5 overflow-hidden'
        } ${verticalRowStateClass} ${isSleeping && !isDragging ? 'opacity-65' : ''} ${
          isDragging && !isDetaching ? 'z-30 shadow-ae-raised ring-1 ring-accent/50 bg-tonal-tile text-chrome opacity-100' : ''
        }`}
        style={dragStyle}
      >
        {hasAccentPip && (
          <span
            aria-hidden="true"
            data-tab-container-rail={
              !collapsed && !inGroupContainer && unifiedMode && workspaceColorHex ? 'true' : undefined
            }
            className={`pointer-events-none absolute rounded-full z-10 ${
              isActive ? 'w-[3px]' : 'w-[2.5px]'
            } ${
              collapsed ? 'start-[2px] top-2.5 bottom-2.5' : isActive ? 'start-1 top-2 bottom-2' : 'start-1.5 top-[9px] bottom-[9px]'
            }`}
            style={{ backgroundColor: accentPipColor }}
          />
        )}
        {dropIndicator === 'before' && (
          <span
            aria-hidden="true"
            className="pointer-events-none absolute top-0 start-2 end-2 h-[2px] rounded-full bg-accent z-20"
          />
        )}
        {dropIndicator === 'after' && (
          <span
            aria-hidden="true"
            className="pointer-events-none absolute bottom-0 start-2 end-2 h-[2px] rounded-full bg-accent z-20"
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
          className={`flex items-center gap-2 min-w-0 h-full text-start cursor-pointer select-none rounded-ae-md focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent ${
            collapsed ? 'w-full justify-center' : `flex-1 ${verticalTitlePadClass}`
          }`}
        >
          {renderStatusIconSlot('md', true)}

          {!collapsed && (
            <>
              <span
                className={`truncate min-w-0 text-caption flex-1 leading-[1.35] py-[1px] ${
                  isActive ? 'font-semibold text-chrome' : 'font-medium'
                }`}
              >
                {title}
              </span>

              {tab.isPrivate && (
                <span
                  title={t('private.badge')}
                  className="inline-flex items-center shrink-0 text-[var(--aether-private-fg)]"
                >
                  <EyeOff strokeWidth={1.75} className="w-3 h-3" />
                </span>
              )}

              {tab.isPinned && <Pin strokeWidth={1.75} className="w-3 h-3 text-chrome-muted shrink-0" />}
            </>
          )}
        </button>

        {collapsed && tab.isPrivate && (
          <span
            title={t('private.badge')}
            className="pointer-events-none absolute top-0.5 end-0.5 text-[var(--aether-private-fg)]"
          >
            <EyeOff strokeWidth={1.75} className="w-2.5 h-2.5" />
          </span>
        )}

        {collapsed &&
          renderCornerAudioBadge(
            '-bottom-1.5 -end-1.5',
            isActive
              ? tab.isPrivate
                ? 'ring-[var(--aether-private-bg-active)]'
                : 'ring-[var(--aether-tonal-tile)]'
              : tab.isPrivate
                ? 'ring-[var(--aether-private-bg)]'
                : 'ring-[var(--aether-sidebar-bg)]'
          )}

        {!collapsed && (hasAudio || showCloseAction || showSplitAction) && (
          <div
            className={`aether-tab-actions-fade pointer-events-none absolute end-1 top-1/2 -translate-y-1/2 flex items-center gap-0.5 rounded-ae-md transition-opacity ${
              hasAudio || showActiveCloseAtRest
                ? 'opacity-100'
                : 'opacity-0 group-hover:opacity-100 group-focus-within:opacity-100'
            }`}
          >
            {showSplitAction && (
              <button
                type="button"
                tabIndex={-1}
                aria-label={t('tabs.openSplit')}
                title={t('tabs.openSplit')}
                onPointerDown={(e) => e.stopPropagation()}
                onMouseDown={(e) => e.stopPropagation()}
                onClick={(e) => {
                  e.stopPropagation();
                  onSplitWithTab?.(tab.id);
                }}
                className="tab-action-btn w-6 h-6 min-w-[24px] min-h-[24px] flex items-center justify-center rounded-ae-sm hover:bg-chrome-surface/80 text-chrome-muted hover:text-chrome transition-opacity duration-ae-micro ease-ae-out shrink-0 opacity-0 pointer-events-none group-hover:opacity-100 group-hover:pointer-events-auto group-focus-within:opacity-100 group-focus-within:pointer-events-auto focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent)] focus-visible:opacity-100 focus-visible:pointer-events-auto"
              >
                <Columns2 strokeWidth={1.75} className="w-3 h-3" />
              </button>
            )}

            {hasAudio && (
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
                className="tab-action-btn pointer-events-auto w-6 h-6 min-w-[24px] min-h-[24px] flex items-center justify-center rounded-ae-sm hover:bg-chrome-surface/80 shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent)]"
              >
                {tab.isMuted ? (
                  <VolumeX strokeWidth={1.75} className="w-3 h-3 text-[var(--aether-danger-fg)]" />
                ) : (
                  <Volume2 strokeWidth={1.75} className="w-3 h-3 text-[var(--aether-success-fg)]" />
                )}
              </button>
            )}

            {showCloseAction && (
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
                className={`tab-action-btn w-6 h-6 min-w-[24px] min-h-[24px] flex items-center justify-center rounded-ae-md hover:bg-chrome-surface/80 text-chrome-muted hover:text-chrome transition-opacity duration-ae-micro ease-ae-out shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent)] ${
                  showActiveCloseAtRest
                    ? 'opacity-75 hover:opacity-100 pointer-events-auto focus-visible:opacity-100'
                    : 'opacity-0 pointer-events-none group-hover:opacity-100 group-hover:pointer-events-auto group-focus-within:opacity-100 group-focus-within:pointer-events-auto focus-visible:opacity-100 focus-visible:pointer-events-auto'
                }`}
              >
                <X strokeWidth={1.75} className="w-3 h-3" />
              </button>
            )}
          </div>
        )}
      </div>
    );
  }
);

TabItem.displayName = 'TabItem';
