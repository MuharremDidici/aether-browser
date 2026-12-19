import React from 'react';
import { SlidersHorizontal } from 'lucide-react';
import { useI18n } from '../../i18n';
import { useOverlayCore, useSettingsCore, useTunnel } from '../../store/useBrowserStore';
import { shouldReduceMotionForEco } from '../../utils/theme';
import { setControlCenterAnchorSource, type ControlCenterAnchorSource } from '../popovers/usePopoverAnchor';
import { getControlCenterDotClass } from './ToolbarPrimitives';

export interface ControlCenterPillProps {
  anchorSource: Exclude<ControlCenterAnchorSource, null>;
  size?: 'sm' | 'md';
  labelBreakpoint?: 'md' | 'xl' | '2xl' | 'never';
  className?: string;
}

/**
 * Shared Control Center trigger pill used across Island, Classic/Vertical Toolbar, and AuraCaptionBar.
 */
export const ControlCenterPill: React.FC<ControlCenterPillProps> = React.memo(
  ({ anchorSource, size = 'md', labelBreakpoint = 'xl', className = '' }) => {
    const { t } = useI18n();
    const { settings } = useSettingsCore();
    const { tunnelStatus } = useTunnel();
    const { activePopover, setActivePopover } = useOverlayCore();

    const isOpen = activePopover === 'control-center';
    const isEcoSurface = shouldReduceMotionForEco(settings.eco?.mode);
    const controlDotClass = getControlCenterDotClass(
      settings.shield.enabled,
      tunnelStatus.mode,
      tunnelStatus.state,
      settings.eco?.mode,
      isEcoSurface
    );

    const sizeClass = size === 'sm' ? 'h-6' : 'h-7';
    const iconClass = size === 'sm' ? 'w-3 h-3 shrink-0' : 'w-3.5 h-3.5 shrink-0';
    const labelVisibilityClass =
      labelBreakpoint === 'never'
        ? 'sr-only'
        : labelBreakpoint === 'md'
          ? 'hidden md:inline'
          : labelBreakpoint === '2xl'
            ? 'hidden 2xl:inline'
            : 'hidden xl:inline';

    return (
      <button
        type="button"
        data-control-center-anchor={anchorSource}
        aria-label={t('controlCenter.title')}
        aria-expanded={isOpen}
        title={t('controlCenter.title')}
        onClick={() => {
          if (!isOpen) setControlCenterAnchorSource(anchorSource);
          setActivePopover(isOpen ? 'none' : 'control-center');
        }}
        className={`app-no-drag inline-flex items-center gap-1.5 ${sizeClass} px-2.5 rounded-full text-[11px] font-semibold leading-none shrink-0 transition-[background-color,color,transform] active:scale-[0.97] ${
          isOpen
            ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shadow-[var(--aether-shadow-rest)]'
            : `${isEcoSurface ? 'bg-tonal-tile' : 'aether-glass bg-tonal-tile'} text-chrome-secondary shadow-[var(--aether-shadow-rest)] hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)]`
        } ${className}`}
      >
        <span
          aria-hidden="true"
          className={`w-1.5 h-1.5 rounded-full shrink-0 ${controlDotClass}`}
        />
        <SlidersHorizontal className={iconClass} />
        <span className={labelVisibilityClass}>{t('controlCenter.title')}</span>
      </button>
    );
  }
);

ControlCenterPill.displayName = 'ControlCenterPill';
