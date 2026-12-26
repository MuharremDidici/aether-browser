import React from 'react';
import { EyeOff, Moon, Volume2, VolumeX, X } from 'lucide-react';
import type { Tab } from '@shared/types';
import { SiteFavicon, type SiteFaviconSize } from '../SiteFavicon';

export interface TabStatusHelpers {
  t: (key: string) => string;
  title: string;
  sleepTooltip: string | undefined;
  reducedMotion: boolean;
}

export function renderTabStatusIconSlot(
  tab: Tab,
  helpers: TabStatusHelpers,
  size: SiteFaviconSize = 'sm',
  framed = false,
  opts?: { borderless?: boolean; dimFavicon?: boolean }
): React.ReactNode {
  return (
    <div
      title={helpers.sleepTooltip}
      className={`relative inline-flex items-center justify-center shrink-0 ${
        !framed ? (size === 'lg' ? 'w-5 h-5' : 'w-4 h-4') : ''
      } ${
        !framed && tab.isSuspended && !tab.isHibernated
          ? 'rounded-ae-sm ring-1 ring-dashed ring-chrome-muted/45'
          : ''
      } ${opts?.dimFavicon ? 'opacity-70' : ''}`}
    >
      <SiteFavicon
        src={tab.favicon}
        url={tab.url}
        title={helpers.title}
        size={size}
        framed={framed}
        borderless={opts?.borderless}
        isLoading={tab.isLoading}
        isHibernated={tab.isHibernated}
        isSuspended={tab.isSuspended}
        reducedMotion={helpers.reducedMotion}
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
}

export function renderCornerAudioBadge(
  tab: Tab,
  t: (key: string) => string,
  onToggleMute: (tabId: string) => void,
  posClass: string,
  badgeRingClass = 'ring-chrome-surface'
): React.ReactNode {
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
      className={`tab-action-btn absolute ${posClass} w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-full focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent)]`}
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
}

interface TabItemHorizontalProps {
  tab: Tab;
  title: string;
  isActive: boolean;
  isSelected: boolean;
  isInSplit: boolean;
  isSleeping: boolean;
  capsule: boolean;
  tabIndex: number;
  reducedMotion: boolean;
  groupColorHex?: string;
  islandColorHex?: string;
  workspaceColorHex?: string;
  unifiedMode: boolean;
  accentLineColor?: string;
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
  t: (key: string) => string;
}

export const TabItemHorizontal: React.FC<TabItemHorizontalProps> = ({
  tab,
  title,
  isActive,
  isSelected,
  isInSplit,
  isSleeping,
  capsule,
  tabIndex,
  reducedMotion,
  groupColorHex,
  islandColorHex,
  workspaceColorHex,
  unifiedMode,
  accentLineColor,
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
  t,
}) => (
  <div
    data-selected={isSelected ? 'true' : undefined}
    data-tab-id={tab.id}
    data-tab-pinned={tab.isPinned ? 'true' : 'false'}
    data-tab-private={tab.isPrivate ? 'true' : undefined}
    onPointerDown={onPointerDown}
    onAuxClick={onAuxClick}
    onMouseEnter={onMouseEnter}
    onMouseLeave={onMouseLeave}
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
                ? 'border border-status-private-border bg-[var(--aether-private-bg-active)]'
                : 'bg-tonal-tile shadow-ae-rest'
            }`
          : `h-[calc(var(--aether-tab-h,34px)-4px)] rounded-ae-md ${
              isSelected
                ? 'bg-accent-soft/40 ring-1 ring-inset ring-accent/70 text-chrome'
                : tab.isPrivate
                  ? 'border border-status-private-border bg-[var(--aether-private-bg)] text-[var(--aether-private-fg)] hover:bg-[var(--aether-private-bg-hover)]'
                  : 'text-chrome-secondary hover:bg-tonal-surface-high hover:text-chrome'
            }`
        : isActive
          ? `tab-active-connected h-[var(--aether-tab-h,34px)] rounded-t-ae-lg text-chrome ${
              tab.isPrivate
                ? 'border border-status-private-border bg-[var(--aether-private-bg-active)]'
                : 'bg-tonal-tile'
            }`
          : `h-[calc(var(--aether-tab-h,34px)-5px)] mb-[3px] rounded-ae-md ${
              isSelected
                ? 'bg-accent-soft/40 ring-1 ring-inset ring-accent/70 text-chrome'
                : tab.isPrivate
                  ? 'border border-status-private-border bg-[var(--aether-private-bg)] text-[var(--aether-private-fg)] hover:bg-[var(--aether-private-bg-hover)]'
                  : 'text-chrome-secondary hover:bg-tonal-surface-high hover:text-chrome'
            }`
    } ${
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
      className={`flex items-center gap-1.5 min-w-0 h-full text-start cursor-pointer select-none rounded-ae-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent ${
        tab.isPinned ? 'w-full justify-center' : 'flex-1'
      }`}
    >
      {renderTabStatusIconSlot(tab, { t, title, sleepTooltip, reducedMotion }, 'sm', false, {
        dimFavicon: isSleeping && !isDragging,
      })}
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
        </>
      )}
    </button>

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
        className="pointer-events-none absolute start-0 top-1 bottom-1 w-[2px] rounded-full bg-accent"
      />
    )}
    {dropIndicator === 'after' && (
      <span
        aria-hidden="true"
        className="pointer-events-none absolute end-0 top-1 bottom-1 w-[2px] rounded-full bg-accent"
      />
    )}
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

    {tab.isPinned && tab.isPrivate && (
      <span
        title={t('private.badge')}
        className="pointer-events-none absolute top-0.5 end-0.5 text-[var(--aether-private-fg)]"
      >
        <EyeOff strokeWidth={1.75} className="w-2.5 h-2.5" />
      </span>
    )}

    {tab.isPinned && renderCornerAudioBadge(tab, t, onToggleMute, '-bottom-0.5 -end-0.5')}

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
            className="tab-action-btn w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-full hover:bg-tonal-surface-high text-chrome-muted hover:text-chrome shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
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
          className={`tab-action-btn w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-full text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high shrink-0 transition-opacity focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent)] ${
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
