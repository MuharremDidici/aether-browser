import React from 'react';
import { ChevronRight, Maximize2, Minus, Plus } from 'lucide-react';
import { MAX_ZOOM_FACTOR, MIN_ZOOM_FACTOR } from '@shared/constants';
import { getContrastTextColor } from '../../../utils/theme';

interface BrowserMenuHeaderProps {
  profileName: string;
  profileColor: string;
  profileGlyph: string;
  profilesTitle: string;
  zoom: number;
  zoomLabel: string;
  resetLabel: string;
  isWebPage: boolean;
  hasActiveTab: boolean;
  fullscreenLabel: string;
  zoomOutShortcut?: string;
  zoomResetShortcut?: string;
  zoomInShortcut?: string;
  fullscreenShortcut?: string;
  onOpenProfiles: () => void;
  onAdjustZoom: (delta: number) => void;
  onResetZoom: () => void;
  onToggleFullscreen: () => void;
}

export const BrowserMenuHeader: React.FC<BrowserMenuHeaderProps> = ({
  profileName,
  profileColor,
  profileGlyph,
  profilesTitle,
  zoom,
  zoomLabel,
  resetLabel,
  isWebPage,
  hasActiveTab,
  fullscreenLabel,
  zoomOutShortcut,
  zoomResetShortcut,
  zoomInShortcut,
  fullscreenShortcut,
  onOpenProfiles,
  onAdjustZoom,
  onResetZoom,
  onToggleFullscreen,
}) => (
  <>
    <button
      type="button"
      onClick={onOpenProfiles}
      className="w-full flex items-center justify-between gap-2.5 px-3 py-2.5 rounded-ae-lg bg-tonal-tile hover:bg-tonal-surface shadow-ae-rest text-start transition-colors"
    >
      <div className="flex items-center gap-2.5 min-w-0">
        <span
          className="w-7 h-7 rounded-full flex items-center justify-center text-micro font-semibold tracking-tight shrink-0"
          style={{
            backgroundColor: profileColor,
            color: getContrastTextColor(profileColor),
          }}
        >
          {profileGlyph}
        </span>
        <div className="min-w-0">
          <div className="text-caption font-semibold text-chrome truncate">{profileName}</div>
          <div className="text-caption text-chrome-muted truncate">{profilesTitle}</div>
        </div>
      </div>
      <ChevronRight className="w-3.5 h-3.5 text-chrome-muted shrink-0 rtl:rotate-180" />
    </button>

    <div className="px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest flex items-center justify-between gap-2">
      <span className="text-caption font-medium text-chrome-secondary shrink-0">
        {zoomLabel}
      </span>
      <div className="flex items-center gap-1">
        <button
          type="button"
          disabled={!isWebPage || !hasActiveTab || zoom <= MIN_ZOOM_FACTOR}
          aria-label={`${zoomLabel} -`}
          title={`${zoomLabel} - (${zoomOutShortcut ?? ''})`}
          onClick={() => onAdjustZoom(-0.1)}
          className="btn-ghost w-7 h-7 rounded-ae-md disabled:opacity-35"
        >
          <Minus className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          disabled={!isWebPage || !hasActiveTab}
          aria-label={`${zoomLabel} ${Math.round(zoom * 100)}% - ${resetLabel}`}
          title={`${resetLabel} (${zoomResetShortcut ?? ''})`}
          onClick={onResetZoom}
          className="min-w-[48px] px-2 py-0.5 rounded-ae-md bg-tonal-surface font-mono text-micro font-semibold text-chrome hover:text-tonal-indigo disabled:opacity-40 tabular-nums text-center transition-colors"
        >
          {Math.round(zoom * 100)}%
        </button>
        <button
          type="button"
          disabled={!isWebPage || !hasActiveTab || zoom >= MAX_ZOOM_FACTOR}
          aria-label={`${zoomLabel} +`}
          title={`${zoomLabel} + (${zoomInShortcut ?? ''})`}
          onClick={() => onAdjustZoom(0.1)}
          className="btn-ghost w-7 h-7 rounded-ae-md disabled:opacity-35"
        >
          <Plus className="w-3.5 h-3.5" />
        </button>
        <span className="h-4 w-px bg-[var(--aether-border)] mx-1" aria-hidden="true" />
        <button
          type="button"
          aria-label={fullscreenLabel}
          title={fullscreenShortcut ? `${fullscreenLabel} (${fullscreenShortcut})` : fullscreenLabel}
          onClick={onToggleFullscreen}
          className="btn-ghost w-7 h-7 rounded-ae-md"
        >
          <Maximize2 className="w-3.5 h-3.5" />
        </button>
      </div>
    </div>
  </>
);
