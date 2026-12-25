import React, { useEffect, useMemo } from 'react';
import { ChevronsRight, Headphones } from 'lucide-react';
import type { Tab } from '@shared/types';
import type { ActivePopover } from '../../store/types';
import { SHARED_DIAL_COLORS, getContrastTextColor } from '../../utils/theme';
import { renderProfileAvatar } from './ToolbarPrimitives';

export interface ToolbarProfileLike {
  name?: string | null;
  avatarEmoji?: string | null;
  avatarColor?: string | null;
}

export function useMediaTabCount(tabs: readonly Tab[]): number {
  return useMemo(
    () => tabs.filter((tab) => tab.isAudible || tab.isMuted || tab.mediaPaused).length,
    [tabs]
  );
}

export function useResponsiveOverflowDismiss(
  overflowMenuOpen: boolean,
  breakpointPx: number,
  setOverflowMenuOpen: (open: boolean) => void
): void {
  useEffect(() => {
    if (!overflowMenuOpen) return;
    const onResize = () => {
      if (window.innerWidth >= breakpointPx) {
        setOverflowMenuOpen(false);
      }
    };
    window.addEventListener('resize', onResize);
    return () => window.removeEventListener('resize', onResize);
  }, [overflowMenuOpen, breakpointPx, setOverflowMenuOpen]);
}

export const MediaHubToolbarButton: React.FC<{
  mediaTabCount: number;
  label: string;
  activePopover: ActivePopover;
  onToggle: () => void;
  wrapperClassName: string;
}> = ({ mediaTabCount, label, activePopover, onToggle, wrapperClassName }) => {
  if (mediaTabCount <= 0) return null;
  return (
    <span className={wrapperClassName}>
      <button
        type="button"
        aria-label={label}
        aria-expanded={activePopover === 'media'}
        title={label}
        onClick={onToggle}
        className={`btn-ghost relative w-8 h-8 rounded-ae-lg shrink-0 hover:bg-[var(--aether-tonal-surface-high)] ${
          activePopover === 'media'
            ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
            : 'text-[var(--aether-tonal-teal)]'
        }`}
      >
        <Headphones className="w-4 h-4" />
        <span className="absolute -top-0.5 -end-0.5 min-w-[16px] h-[16px] px-1 rounded-full bg-[var(--aether-tonal-teal)] text-micro font-mono font-bold text-[var(--aether-tonal-on-teal)] flex items-center justify-center tabular-nums">
          {mediaTabCount}
        </span>
      </button>
    </span>
  );
};

export const ToolbarOverflowButton: React.FC<{
  buttonRef: React.RefObject<HTMLButtonElement | null>;
  label: string;
  open: boolean;
  onToggle: () => void;
  wrapperClassName: string;
}> = ({ buttonRef, label, open, onToggle, wrapperClassName }) => (
  <span className={wrapperClassName}>
    <button
      ref={buttonRef}
      type="button"
      aria-label={label}
      aria-expanded={open}
      title={label}
      onClick={onToggle}
      className={`btn-ghost w-8 h-8 rounded-ae-lg shrink-0 hover:bg-[var(--aether-tonal-surface-high)] ${
        open ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]' : ''
      }`}
    >
      <ChevronsRight className="w-4 h-4 rtl:rotate-180" />
    </button>
  </span>
);

export const ToolbarProfileAvatarButton: React.FC<{
  buttonRef: React.RefObject<HTMLButtonElement | null>;
  activeProfile: ToolbarProfileLike | null;
  label: string;
  open: boolean;
  onToggle: () => void;
}> = ({ buttonRef, activeProfile, label, open, onToggle }) => {
  const avatarBg = activeProfile?.avatarColor || SHARED_DIAL_COLORS[0];
  return (
    <button
      ref={buttonRef}
      type="button"
      data-popover-trigger="profiles"
      aria-label={label}
      aria-expanded={open}
      title={activeProfile ? `${activeProfile.name} · ${label}` : label}
      onClick={onToggle}
      className={`app-no-drag w-7 h-7 rounded-full border border-chrome flex items-center justify-center text-micro font-semibold shrink-0 transition-[border-color,transform] active:scale-[0.96] ${
        open
          ? 'border-accent ring-2 ring-[var(--aether-accent-ring)]'
          : 'hover:border-chrome-strong'
      }`}
      style={{
        backgroundColor: avatarBg,
        color: getContrastTextColor(avatarBg),
      }}
    >
      {renderProfileAvatar(activeProfile)}
    </button>
  );
};

export const ToolbarLoadingBar: React.FC<{ isLoading?: boolean }> = ({ isLoading }) => {
  if (!isLoading) return null;
  return (
    <div className="pointer-events-none absolute bottom-0 inset-x-0 h-[2px] bg-transparent overflow-hidden">
      <div className="h-full bg-accent rounded-full aether-loading-bar" />
    </div>
  );
};
