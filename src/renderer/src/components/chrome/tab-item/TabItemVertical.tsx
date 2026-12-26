import React, { useState } from 'react';
import { Columns2, EyeOff, Pin, Volume2, VolumeX, X } from 'lucide-react';
import type { Tab } from '@shared/types';
import { renderCornerAudioBadge, renderTabStatusIconSlot } from './TabItemHorizontal';

interface TabItemVerticalProps {
  tab: Tab;
  title: string;
  isActive: boolean;
  isSelected: boolean;
  isInSplit: boolean;
  isSleeping: boolean;
  tabIndex: number;
  collapsed: boolean;
  favoriteTile: boolean;
  reducedMotion: boolean;
  groupColorHex?: string;
  islandColorHex?: string;
  workspaceColorHex?: string;
  unifiedMode: boolean;
  inGroupContainer: boolean;
  sleepTooltip?: string;
  isDragging: boolean;
  isDetaching: boolean;
  dragStyle?: React.CSSProperties;
  dropIndicator: 'before' | 'after' | null;
  onPointerDown: (e: React.PointerEvent<HTMLDivElement>) => void;
  onAuxClick: (e: React.MouseEvent) => void;
  onMouseEnter: (e: React.MouseEvent<HTMLDivElement>) => void;
  onMouseLeave: () => void;
  onContextMenu: (e: React.MouseEvent, tabId: string) => void;
  onTriggerKeyDown: (e: React.KeyboardEvent<HTMLButtonElement>) => void;
  onActivate: (tabId: string) => void;
  onClose: (tabId: string) => void;
  onToggleMute: (tabId: string) => void;
  onSplitWithTab?: (tabId: string) => void;
  t: (key: string) => string;
}

export const TabItemVertical: React.FC<TabItemVerticalProps> = ({
  tab,
  title,
  isActive,
  isSelected,
  isInSplit,
  isSleeping,
  tabIndex,
  collapsed,
  favoriteTile,
  reducedMotion,
  groupColorHex,
  islandColorHex,
  workspaceColorHex,
  unifiedMode,
  inGroupContainer,
  sleepTooltip,
  isDragging,
  isDetaching,
  dragStyle,
  dropIndicator,
  onPointerDown,
  onAuxClick,
  onMouseEnter,
  onMouseLeave,
  onContextMenu,
  onTriggerKeyDown,
  onActivate,
  onClose,
  onToggleMute,
  onSplitWithTab,
  t,
}) => {
  const [rowFocused, setRowFocused] = useState(false);

  // Arc-style square Favorites / Essentials tile for pinned vertical tabs
  if (favoriteTile) {
    return (
      <div
        data-selected={isSelected ? 'true' : undefined}
        data-tab-id={tab.id}
        data-tab-pinned="true"
        data-tab-private={tab.isPrivate ? 'true' : undefined}
        data-tab-group-id={tab.groupId || undefined}
        onPointerDown={onPointerDown}
        onAuxClick={onAuxClick}
        onMouseEnter={onMouseEnter}
        onMouseLeave={onMouseLeave}
        onContextMenu={(e) => onContextMenu(e, tab.id)}
        className={`relative flex items-center justify-center h-10 rounded-ae-lg border cursor-pointer transition-colors duration-ae-micro ease-ae-out ${
          tab.isPrivate
            ? isActive
              ? 'bg-[var(--aether-private-bg-active)] border-status-private-border surface-specular shadow-ae-rest'
              : isSelected
                ? 'bg-accent-soft/40 border-accent/70 ring-1 ring-inset ring-accent/40'
                : 'bg-[var(--aether-private-bg)] border-status-private-border text-[var(--aether-private-fg)] hover:bg-[var(--aether-private-bg-hover)]'
            : isActive
              ? 'bg-tonal-tile border-chrome-strong shadow-ae-rest ring-1 ring-inset ring-accent/25 surface-specular'
              : isSelected
                ? 'bg-accent-soft/40 border-accent/70 ring-1 ring-inset ring-accent/40'
                : 'bg-tonal-surface-low border-chrome hover:bg-tonal-surface-high hover:border-chrome-strong'
        } ${
          isDragging && !isDetaching
            ? 'z-chromeOverlay shadow-ae-raised ring-1 ring-accent/50 opacity-100'
            : ''
        }`}
        style={dragStyle}
      >
        <button
          type="button"
          role="tab"
          tabIndex={tabIndex}
          aria-selected={isActive}
          aria-label={title}
          onKeyDown={onTriggerKeyDown}
          onClick={() => onActivate(tab.id)}
          className="w-full h-full flex items-center justify-center rounded-ae-lg cursor-pointer select-none focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent"
        >
          {renderTabStatusIconSlot(tab, { t, title, sleepTooltip, reducedMotion }, 'lg', true, {
            borderless: true,
            dimFavicon: isSleeping && !isDragging,
          })}
        </button>
        {dropIndicator === 'before' && (
          <span
            aria-hidden="true"
            className="pointer-events-none absolute start-0 top-1.5 bottom-1.5 w-[2px] rounded-full bg-accent"
          />
        )}
        {dropIndicator === 'after' && (
          <span
            aria-hidden="true"
            className="pointer-events-none absolute end-0 top-1.5 bottom-1.5 w-[2px] rounded-full bg-accent"
          />
        )}
        {tab.isPrivate && (
          <span
            title={t('private.badge')}
            className="pointer-events-none absolute top-1 start-1 text-[var(--aether-private-fg)]"
          >
            <EyeOff strokeWidth={1.75} className="w-2.5 h-2.5" />
          </span>
        )}
        {renderCornerAudioBadge(
          tab,
          t,
          onToggleMute,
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
      ? 'aether-tab-row-private aether-tab-row-active bg-[var(--aether-private-bg-active)] text-chrome surface-specular border-status-private-border shadow-ae-rest'
      : isSelected
        ? 'aether-tab-row-private aether-tab-row-selected bg-accent-soft/40 text-chrome border-transparent ring-1 ring-inset ring-accent/70'
        : 'aether-tab-row-private aether-tab-row-inactive bg-[var(--aether-private-bg)] border-status-private-border text-[var(--aether-private-fg)] hover:bg-[var(--aether-private-bg-hover)]'
    : isActive
      ? 'aether-tab-row-active bg-tonal-tile text-chrome surface-specular border-chrome shadow-ae-rest'
      : isSelected
        ? 'aether-tab-row-selected bg-accent-soft/40 text-chrome border-transparent ring-1 ring-inset ring-accent/70'
        : inGroupContainer
          ? 'aether-tab-row-inactive aether-tab-row-in-group border-transparent text-chrome-secondary hover:text-chrome'
          : 'aether-tab-row-inactive border-transparent text-chrome-secondary hover:bg-tonal-surface-high hover:text-chrome';

  // UX-04: Make Split action keyboard-reachable whenever its row is focusable or focused
  const splitActionTabIndex = tabIndex === 0 || rowFocused ? 0 : -1;

  return (
    <div
      data-selected={isSelected ? 'true' : undefined}
      data-tab-id={tab.id}
      data-tab-pinned={tab.isPinned ? 'true' : 'false'}
      data-tab-private={tab.isPrivate ? 'true' : undefined}
      data-tab-group-id={tab.groupId || undefined}
      onPointerDown={onPointerDown}
      onAuxClick={onAuxClick}
      onMouseEnter={onMouseEnter}
      onMouseLeave={onMouseLeave}
      onFocus={() => setRowFocused(true)}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
          setRowFocused(false);
        }
      }}
      onContextMenu={(e) => onContextMenu(e, tab.id)}
      className={`group relative flex items-center h-[var(--aether-vertical-row-h,36px)] rounded-ae-lg border cursor-pointer transition-colors duration-ae-micro ease-ae-out ${
        collapsed ? 'justify-center px-0 w-9 mx-auto' : 'w-full ps-3 pe-1.5 overflow-hidden'
      } ${verticalRowStateClass} ${
        isDragging && !isDetaching
          ? 'z-chromeOverlay shadow-ae-raised ring-1 ring-accent/50 bg-tonal-tile text-chrome opacity-100'
          : ''
      }`}
      style={dragStyle}
    >
      <button
        type="button"
        role="tab"
        tabIndex={tabIndex}
        aria-selected={isActive}
        aria-label={title}
        onKeyDown={onTriggerKeyDown}
        onClick={() => onActivate(tab.id)}
        className={`flex items-center gap-2 min-w-0 h-full text-start cursor-pointer select-none rounded-ae-md focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent ${
          collapsed ? 'w-full justify-center' : `flex-1 ${verticalTitlePadClass}`
        }`}
      >
        {renderTabStatusIconSlot(tab, { t, title, sleepTooltip, reducedMotion }, 'md', true, {
          dimFavicon: isSleeping && !isDragging,
        })}

        {!collapsed && (
          <>
            <span
              style={
                isSleeping && !isActive && !isDragging
                  ? { color: 'var(--aether-text-hibernated, var(--aether-text-secondary))' }
                  : undefined
              }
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

      {hasAccentPip && (
        <span
          aria-hidden="true"
          data-tab-container-rail={
            !collapsed && !inGroupContainer && unifiedMode && workspaceColorHex ? 'true' : undefined
          }
          className={`pointer-events-none absolute rounded-full ${
            isActive ? 'w-[3px]' : 'w-[2.5px]'
          } ${
            collapsed
              ? 'start-[2px] top-2.5 bottom-2.5'
              : isActive
                ? 'start-1 top-2 bottom-2'
                : 'start-1.5 top-[9px] bottom-[9px]'
          }`}
          style={{ backgroundColor: accentPipColor }}
        />
      )}
      {dropIndicator === 'before' && (
        <span
          aria-hidden="true"
          className="pointer-events-none absolute top-0 start-2 end-2 h-[2px] rounded-full bg-accent"
        />
      )}
      {dropIndicator === 'after' && (
        <span
          aria-hidden="true"
          className="pointer-events-none absolute bottom-0 start-2 end-2 h-[2px] rounded-full bg-accent"
        />
      )}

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
          tab,
          t,
          onToggleMute,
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
              tabIndex={splitActionTabIndex}
              aria-label={t('tabs.openSplit')}
              title={t('tabs.openSplit')}
              onPointerDown={(e) => e.stopPropagation()}
              onMouseDown={(e) => e.stopPropagation()}
              onClick={(e) => {
                e.stopPropagation();
                onSplitWithTab?.(tab.id);
              }}
              className="tab-action-btn w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-ae-sm hover:bg-chrome-surface/80 text-chrome-muted hover:text-chrome transition-opacity duration-ae-micro ease-ae-out shrink-0 opacity-0 pointer-events-none group-hover:opacity-100 group-hover:pointer-events-auto group-focus-within:opacity-100 group-focus-within:pointer-events-auto focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent)] focus-visible:opacity-100 focus-visible:pointer-events-auto"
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
              className="tab-action-btn pointer-events-auto w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-ae-sm hover:bg-chrome-surface/80 shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent)]"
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
              className={`tab-action-btn w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-ae-md hover:bg-chrome-surface/80 text-chrome-muted hover:text-chrome transition-opacity duration-ae-micro ease-ae-out shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent)] ${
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
};
